#include <gua/testing_client.hpp>
#include <iostream>

int main()
{
    try { gua::testing::Cancellation token; }
    catch (const std::runtime_error& error) {
        if (std::string_view(error.what()) != "Gua Testing ABI 1 required") return 2;
        std::cout << "C++ refused ABI 2 before allocating a handle\n";
        return 0;
    }
    return 1;
}
