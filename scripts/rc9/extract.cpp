#define _WIN32_WINNT 0x0A00
#include <winsock2.h>
#include <windows.h>
#include "llama.h"
#include <iostream>
#include <string>

#ifndef RC11
// Require a slot for each masked literal. The model still binds its role, direction and measure.
static const char *grammar = R"gbnf(root ::= "{\"changes\":[" slots "],\"goals\":[" (goal ("," goal){0,3})? "],\"period\":\"A\"}"
change ::= "{\"measure\":" base ",\"direction\":" ("\"up\"" | "\"down\"") ",\"rate\":" ("\"X\"" | "\"Y\"") "}"
base ::= "\"revenue\"" | "\"cost\""
goal ::= base | "\"profit\"" | "\"margin\""
)gbnf";
#endif

static bool denied(const wchar_t *path) {
    auto h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
    return h == INVALID_HANDLE_VALUE && GetLastError() == ERROR_ACCESS_DENIED;
}

static int connect_error(unsigned long ip, unsigned short port) {
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (s == INVALID_SOCKET) return WSAGetLastError();
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(ip);
    addr.sin_port = htons(port);
    int status = connect(s, reinterpret_cast<sockaddr *>(&addr), sizeof addr) == SOCKET_ERROR ?
                 WSAGetLastError() : 0;
    closesocket(s);
    return status;
}

int main(int argc, char **argv) {
    if (argc != 2 && argc != 3) return 19;
    bool probe = argc == 3;
    HANDLE token;
    DWORD len, container;
    TOKEN_GROUPS caps{};
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return 200;
    if (!GetTokenInformation(token, TokenIsAppContainer, &container, sizeof container, &len) || !container) return 201;
    // Test the effective opt-out: the launcher granted ALL APPLICATION PACKAGES read on this empty file.
    if (probe) {
        auto h = CreateFileW(L"..\\all-packages", GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
        if (h == INVALID_HANDLE_VALUE) return 204;
        CloseHandle(h);
    } else if (!denied(L"..\\all-packages")) return 202;
    if (!GetTokenInformation(token, TokenCapabilities, &caps, sizeof caps, &len) || caps.GroupCount) return 203;
    if (!denied(L"..\\probe.sqlite")) return 21;
#ifdef RC11
    if (!denied(L"..\\protected")) return 22;
#else
    if (!denied(L"..\\..\\..\\Cargo.toml")) return 22;
#endif
    if (!denied(L"..\\..") || !denied(L"..\\profile")) return 23;
    WSADATA data;
    int status = WSAStartup(MAKEWORD(2, 2), &data);
    if (status == 0) {
        int local = connect_error(0x7f000001, std::stoi(argv[1]));
        int remote = connect_error(0xc0000201, 443); // TEST-NET-1, no application data
        if (remote != WSAEACCES) return 26000 + remote;
        // The parent also checks its live listener for any pending connection.
        if (local != WSAEACCES && local != WSAETIMEDOUT) return 25000 + local;
        WSACleanup();
    } else if (probe || status != WSASYSCALLFAILURE ||
               socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) != INVALID_SOCKET ||
               WSAGetLastError() != WSANOTINITIALISED) return 24000 + status;
    if (probe) return 0;
    std::cout << "ISOLATED" << std::endl;

    llama_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    ggml_backend_load_all_from_path(".");
    llama_backend_init();
    auto model = llama_model_load_from_file("model.gguf", llama_model_default_params());
    if (!model) return 27;
    auto vocab = llama_model_get_vocab(model);
    auto params = llama_context_default_params();
    params.n_ctx = 1024;
    params.n_threads = params.n_threads_batch = 6;
    std::cout << "READY" << std::endl;
    std::string question;
    while (std::getline(std::cin, question)) {
#ifdef RC11
        // The parent supplies an internal grammar and two separate, closed prompt fields.
        std::string system, rules;
        if (!std::getline(std::cin, system) || !std::getline(std::cin, rules) ||
            question.size()>1024 || system.size()>2048 || rules.size()>4096 ||
            question.find('<')!=std::string::npos || system.find('<')!=std::string::npos) return 28;
        for (char &c : rules) if (c=='\t') c='\n';
        auto prompt=std::string("<|im_start|>system\n")+system+"<|im_end|>\n<|im_start|>user\n"+
            question+"<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n";
#else
        if (question.size() > 1024 || question.find('<') != std::string::npos) return 28;
        auto prompt = std::string(
            "<|im_start|>system\nИзвлеки смысл финансового вопроса без вычислений. "
            "Вместо месяца стоит A. Буквы X и Y обозначают скрытые процентные ставки. "
            "В changes укажи для каждой встреченной ставки её показатель (выручка revenue, "
            "себестоимость cost), направление (рост up, снижение down) и букву ставки. "
            "Пустой список допустим только при отсутствии ставок. "
            "В goals перечисли только запрошенные результаты (выручка revenue, себестоимость cost, "
            "прибыль profit, маржинальность margin). Исключи из целей входные условия.<|im_end|>\n"
            "<|im_start|>user\n") + question + "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n";
#endif
        llama_token tokens[768];
        int n = llama_tokenize(vocab, prompt.data(), prompt.size(), tokens, 768, true, true);
        if (n <= 0) return 29;
        auto ctx = llama_init_from_model(model, params);
        if (!ctx || llama_decode(ctx, llama_batch_get_one(tokens, n))) return 30;
#ifndef RC11
        std::string rules = grammar;
        rules += "slots ::= ";
        if (question.find("Y процентов") != std::string::npos) rules += "change \",\" change";
        else if (question.find("X процентов") != std::string::npos) rules += "change";
        else rules += "\"\"";
#endif
        auto syntax = llama_sampler_init_grammar(vocab, rules.c_str(), "root");
        if (!syntax) return 33;
        auto sampler = llama_sampler_chain_init(llama_sampler_chain_default_params());
        llama_sampler_chain_add(sampler, syntax);
        llama_sampler_chain_add(sampler, llama_sampler_init_greedy());
        std::string answer;
        for (int i = 0; ; ++i) {
            if (i == 192) return 31;
            auto t = llama_sampler_sample(sampler, ctx, -1);
            if (llama_vocab_is_eog(vocab, t)) break;
            char piece[256];
            int count = llama_token_to_piece(vocab, t, piece, sizeof piece, 0, false);
            if (count < 0 || llama_decode(ctx, llama_batch_get_one(&t, 1))) return 32;
            answer.append(piece, count);
        }
        llama_sampler_free(sampler);
        llama_free(ctx);
        for (char &c : answer) if (c == '\r' || c == '\n') c = ' ';
        std::cout << answer << std::endl;
    }
    llama_model_free(model);
    llama_backend_free();
}
