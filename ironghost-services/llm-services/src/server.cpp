#include "server.hpp"
#include "server_protocol.hpp"

#include <sys/socket.h>
#include <sys/un.h>
#include <sys/select.h>
#include <unistd.h>
#include <fcntl.h>
#include <csignal>
#include <cstring>
#include <iostream>
#include <cerrno>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <utility>

LLMServer* LLMServer::instance = nullptr;

LLMServer::LLMServer(LLM& llm, ServerEndpoint endpoint, Handler handler)
    : endpoint(std::move(endpoint)), handler(std::move(handler)), llm(llm) {
    
    // creation of the self-interrupt pipe
    if (pipe(shutdown_pipe) < 0) {
        perror("[SERVER] pipe creation failed");
        std::exit(1);
    }

    // write end of the pipe must be non-blocking to avoid any blocking in the signal handler
    fcntl(shutdown_pipe[1], F_SETFL, O_NONBLOCK);

    instance = this;
}

LLMServer::~LLMServer() {
    if (server_fd >= 0) close(server_fd);
    if (shutdown_pipe[0] >= 0) close(shutdown_pipe[0]);
    if (shutdown_pipe[1] >= 0) close(shutdown_pipe[1]);
    if (endpoint.transport == ServerTransport::Unix) {
        unlink(endpoint.socket_path.c_str());
    }
}

void LLMServer::signal_handler(int) {
    if (instance) {
        instance->stop();
    }
}

void LLMServer::stop() {
    llm.request_cancel();

    if (running.exchange(false)) {
        char byte = 1;
        
        // writing 1 byte immediately wakes up select() in run()
        const ssize_t ignored = write(shutdown_pipe[1], &byte, 1);

        (void)ignored;
    }
}

int LLMServer::create_socket() {
    switch (endpoint.transport) {
        case ServerTransport::Unix:
            return create_socket_uds();

        case ServerTransport::Tcp:
            return create_socket_tcp();
    }

    throw std::runtime_error(
        "[SERVER] Unsupported server transport"
    );
}

int LLMServer::create_socket_uds() {
    // clean previous socket
    unlink(endpoint.socket_path.c_str());

    // create socket
    const int fd = socket(AF_UNIX, SOCK_STREAM, 0);   // file descriptor
    if (fd < 0) {
        throw std::runtime_error(
            "[UDS] ERROR: cannot create UDS socket"
        );
    }

    // prepare address
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    std::strncpy(addr.sun_path, endpoint.socket_path.c_str(), sizeof(addr.sun_path) - 1);

    // binder
    if (bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) < 0) {
        close(fd);
        throw std::runtime_error(
            "[UDS] ERROR: cannot bind UDS socket: " + endpoint.socket_path
        );
    }

    // listen
    if (listen(fd, 8) < 0) {
        close(fd);
        throw std::runtime_error(
            "[UDS] ERROR: cannot listen on UDS socket"
        );
    }

    return fd;
}

int LLMServer::create_socket_tcp() {
    const int fd = socket(AF_INET, SOCK_STREAM, 0);

    if (fd < 0) {
        throw std::runtime_error(
            "[TCP] ERROR: cannot create TCP socket"
        );
    }

    int yes = 1;

    setsockopt(
        fd,
        SOL_SOCKET,
        SO_REUSEADDR,
        &yes,
        sizeof(yes)
    );

    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(endpoint.port);

    if (
        inet_pton(
            AF_INET,
            endpoint.bind_address.c_str(),
            &addr.sin_addr
        ) != 1
    ) {
        close(fd);
        throw std::runtime_error(
            "[TCP] ERROR: invalid TCP bind address"
        );
    }

    if (
        bind(
            fd,
            reinterpret_cast<sockaddr*>(&addr),
            sizeof(addr)
        ) < 0
    ) {
        close(fd);
        throw std::runtime_error(
            "[TCP] ERROR: cannot bind TCP socket"
        );
    }

    if (listen(fd, 8) < 0) {
        close(fd);
        throw std::runtime_error(
            "[TCP] ERROR: cannot listen on TCP socket"
        );
    }

    return fd;
}

void LLMServer::run() {
    // catch interrupts
    std::signal(SIGINT,  LLMServer::signal_handler);
    std::signal(SIGTERM, LLMServer::signal_handler);

    server_fd   = create_socket();
    running     = true;

    std::cout
        << "[SERVER] listening on "
        << endpoint.to_string()
        << '\n';

    while (running) {
        fd_set readfds;
        FD_ZERO(&readfds);
        FD_SET(server_fd, &readfds);
        FD_SET(shutdown_pipe[0], &readfds);

        int max_fd = std::max(server_fd, shutdown_pipe[0]);

        // blocking wait without timeout (no CPU waste)
        // unlocked only if a client connects or if stop() is called (via signal)
        int activity = select(max_fd + 1, &readfds, nullptr, nullptr, nullptr);

        if (activity < 0) {
            if (errno == EINTR) continue;   // interrupted by signal, continue
            break;  // other error, exit loop
        }

        // if the activity comes from the shutdown_pipe, we stop gracefully
        if (FD_ISSET(shutdown_pipe[0], &readfds)) {
            break;
        }

        // if the activity comes from the server_fd, we accept a client
        if (FD_ISSET(server_fd, &readfds)) {

            // 1. Accept ready client connection
            const int client_fd = accept(server_fd, nullptr, nullptr);
            
            if (client_fd < 0) continue;

            std::cout
                << "[SERVER] accepted client fd="
                << client_fd
                << '\n';

            // 2. Set callback for this specific client
            llm.set_stream_callback(
                [this, client_fd](const std::string& piece) {

                    // stream to client
                    if (!send_frame(
                        client_fd,
                        FrameType::Content,
                        piece
                    )) {
                        std::cerr
                            << "[SERVER] Client disconnected; "
                            << "cancelling generation\n";

                        llm.request_cancel();
                    }
                }
            );

            // 3. Read request
            Frame frame;

            if (!read_frame(client_fd, frame)) {
                llm.set_stream_callback(nullptr);
                close(client_fd);
                continue;
            }

            if (frame.type != FrameType::Request) {
                send_frame(
                    client_fd,
                    FrameType::Error,
                    R"({"code":"invalid_frame","message":"expected REQUEST"})"
                );
                llm.set_stream_callback(nullptr);
                close(client_fd);
                continue;
            }

            // 4. Handle request
            const GenerationResult result = handler(frame.payload);

            const FrameType terminal_type =
                is_generation_error(result.reason)
                    ? FrameType::Error
                    : FrameType::End;

            const std::string terminal_payload =
                std::string(R"({"reason":")")
                + stop_reason_to_string(result.reason)
                + R"("})";

            if (!send_frame(
                client_fd,
                terminal_type,
                terminal_payload
            )) {
                std::cerr
                    << "[SERVER] failed to send END frame\n";
            }

            std::cout
                << "[SERVER] generation end fd="
                << client_fd
                << '\n';

            llm.set_stream_callback(nullptr);

            close(client_fd);

            std::cout
                << "[SERVER] closed client fd="
                << client_fd
                << '\n';

            // The response has been handed off before we pay the cost of
            // preparing the LLM for the next request.
            const auto reset_start = std::chrono::steady_clock::now();
            
            llm.prepare_next_request();

            const auto reset_end = std::chrono::steady_clock::now();

            std::cout
                << "[LLM] Preparing next request took "
                << std::chrono::duration_cast<std::chrono::milliseconds>(reset_end - reset_start).count()
                << " ms\n";

        }
    }

    std::cout << "\n[SERVER] Cleaning up resources..." << std::endl;
    
    // RAII destructors will handle closing file descriptors and unlinking the socket path
}

// Send response to the client. Only used for non-streaming responses.
void LLMServer::send_response(int client_fd, const std::string& response) {

    if (!send_frame(
        client_fd,
        FrameType::Content,
        response
    )) {
        std::cerr
            << "[SERVER] failed to send response\n";
    }
}