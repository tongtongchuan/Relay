#include <chrono>
#include <cstdio>
#include <iostream>
#include <string>
#include <string_view>
#include <thread>

int main(int argc, char *argv[])
{
    if (argc != 2)
        return 1;

    const std::string_view mode(argv[1]);
    if (mode == "stalled") {
        std::cout << "{}\n" << std::flush;
        std::this_thread::sleep_for(std::chrono::seconds(15));
        return 0;
    }
    if (mode == "drain") {
        std::string line;
        while (std::getline(std::cin, line))
            std::cout << "{\"length\":" << line.size() << "}\n" << std::flush;
        return 0;
    }
    if (mode == "exchange") {
        // Stop inside the UTF-8 encoding of U+4E2D until the parent replies.
        std::cout << "{\"id\":1}\n{\"text\":\"\xe4" << std::flush;
        std::cerr << R"({"id":0})" << std::flush;

        std::string request;
        if (!std::getline(std::cin, request) || std::cin.eof())
            return 2;
        std::cout << "\xb8\xad\xe6\x96\x87\"}\n" << request << '\n' << std::flush;

        if (!std::getline(std::cin, request) || std::cin.eof() || std::cin.peek() != EOF)
            return 3;
        std::cout << request << '\n';
        return 0;
    }
    if (mode == "burst") {
        const std::string diagnostic(4096, 'x');
        for (int id = 0; id < 8192; ++id) {
            if (id % 256 == 0)
                std::cerr << diagnostic;
            std::cout << "{\"id\":" << id << "}\n";
        }
        return 0;
    }
    if (mode == "incomplete") {
        std::cout << "{\"id\":1}\n{\"id\":2}\n{\"id\":3}";
        return 23;
    }
    if (mode == "wait") {
        std::cout << "{}\n" << std::flush;
        std::cin.get();
        return 0;
    }
    return 1;
}
