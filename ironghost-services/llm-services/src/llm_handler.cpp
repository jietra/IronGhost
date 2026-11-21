#include "llm_handler.hpp"
#include <chrono>
#include <iostream>

LLMHandler::LLMHandler(LLM& llm): llm(llm) {}

GenerationResult LLMHandler::operator()(const std::string& prompt) {

    const auto start = std::chrono::steady_clock::now();

    const GenerationResult result = llm.generate(prompt);

    const auto end = std::chrono::steady_clock::now();

    std::cout << "[LLM] Generation took "
              << std::chrono::duration_cast<std::chrono::milliseconds>(end - start).count()
              << " ms\n";

    return result;
    
}