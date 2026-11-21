#pragma once

#include <string>
#include <functional>
#include <atomic>
#include "llm.hpp"
#include "config.hpp"

class LLMServer {
    public:
        using Handler = std::function<GenerationResult(const std::string&)>;

        LLMServer(
            LLM&            llm,
            ServerEndpoint  endpoint,
            Handler         handler
        );

        ~LLMServer();   // Destructor

        void run();
        void stop();    // Method to stop the server gracefully

    private:
        ServerEndpoint  endpoint;
        Handler         handler;
        LLM&            llm;

        int                 server_fd{-1};  // File descriptor for the server socket
        int                 shutdown_pipe[2]{-1, -1};   // Pipe for signaling shutdown
        std::atomic<bool>   running{false}; // Atomic flag to indicate if the server is running

        static LLMServer* instance;         // Static instance pointer for signal handling

        /// @brief Signal handler for graceful shutdown
        /// @param sig Signal number
        static void signal_handler(int sig);

        int         create_socket();
        int         create_socket_uds();
        int         create_socket_tcp();
        std::string read_request(int client_fd);

        /// @brief Send response to the client. Only used for non-streaming responses.
        /// @param client_fd File descriptor of the client socket.
        /// @param response Response string to send.
        void        send_response(int client_fd, const std::string& response);
};
