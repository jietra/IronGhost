#pragma once

#include "llm.hpp"

#include <cstdint>
#include <filesystem>
#include <string>

enum class ServerTransport {
    Unix,
    Tcp
};

struct ServerEndpoint {
    ServerTransport transport = ServerTransport::Unix;

    // UDS
    std::string socket_path;

    // TCP
    std::string bind_address = "127.0.0.1";
    uint16_t    port         = 0;

    std::string to_string() const {
        switch (transport) {
            case ServerTransport::Unix:
                return "unix:" + socket_path;

            case ServerTransport::Tcp:
                return "tcp:"
                    + bind_address
                    + ":"
                    + std::to_string(port);
        }

        return "unknown:";
    }
};

struct RuntimeParams {
    int32_t threads      = 8;
    int32_t gpu_layers   = 0;
    int32_t context_size = 32768;
};

struct BehaviorParams {
    bool amnesia      = true;
    bool enable_debug = false;
    bool print_prompt = false;
};

struct ServiceConfig {
    std::string id;

    std::filesystem::path model_path;
    std::filesystem::path system_prompt_path;
    std::filesystem::path grammar_path;

    ServerEndpoint endpoint;

    RuntimeParams  runtime;
    SamplingParams sampling;
    BehaviorParams behavior;
};

ServiceConfig load_service_config(
    const std::filesystem::path& config_path,
    const std::string&           service_id
);