// Test harness only. The worker must never inherit the operator's token or environment.
#define _WIN32_WINNT 0x0A00
#include <winsock2.h>
#include <windows.h>
#include <userenv.h>
#include <aclapi.h>
#include <string>
#include <vector>

int wmain(int argc, wchar_t **argv) {
    if (argc != 2) return 10;
    std::wstring dir = argv[1];
    auto name = L"PrivacyGate." + dir.substr(dir.find_last_of(L'\\') + 1);
    SECURITY_CAPABILITIES caps{};
    if (FAILED(CreateAppContainerProfile(name.c_str(), name.c_str(), name.c_str(),
                                         nullptr, 0, &caps.AppContainerSid))) return 11;
    struct Cleanup {
        PCWSTR name;
        ~Cleanup() { DeleteAppContainerProfile(name); }
    } cleanup{name.c_str()};
    dir += L"\\box";
    EXPLICIT_ACCESSW access{};
    access.grfAccessPermissions = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
    access.grfAccessMode = GRANT_ACCESS;
    access.grfInheritance = SUB_CONTAINERS_AND_OBJECTS_INHERIT;
    BuildTrusteeWithSidW(&access.Trustee, caps.AppContainerSid);
    PACL oldAcl, acl;
    PSECURITY_DESCRIPTOR sd;
    if (GetNamedSecurityInfoW(dir.data(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                              nullptr, nullptr, &oldAcl, nullptr, &sd) ||
        SetEntriesInAclW(1, &access, oldAcl, &acl) ||
        SetNamedSecurityInfoW(dir.data(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                              nullptr, nullptr, acl, nullptr)) return 12;

    auto job = CreateJobObjectW(nullptr, nullptr);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    if (!SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof limits)) return 13;

    STARTUPINFOEXW si{};
    si.StartupInfo.cb = sizeof si;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    HANDLE pipes[] = { GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE) };
    for (auto h : pipes) {
        if (GetFileType(h) != FILE_TYPE_PIPE || !SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)) return 14;
    }
    si.StartupInfo.hStdInput = pipes[0];
    si.StartupInfo.hStdOutput = pipes[1];
    SIZE_T size = 0;
    InitializeProcThreadAttributeList(nullptr, 4, 0, &size);
    std::vector<char> buffer(size);
    auto list = si.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(buffer.data());
    DWORD lpac = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    if (!InitializeProcThreadAttributeList(list, 4, 0, &size) ||
        !UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps, sizeof caps, nullptr, nullptr) ||
        !UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_JOB_LIST, &job, sizeof job, nullptr, nullptr) ||
        !UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, pipes, sizeof pipes, nullptr, nullptr)) return 15;
    std::wstring env;
    for (auto key : {L"APPDATA=", L"LOCALAPPDATA=", L"TEMP=", L"TMP=", L"USERPROFILE="}) {
        env += key + dir + L'\0';
    }
    env += std::wstring(L"SystemDrive=C:") + L'\0' + L"SystemRoot=C:\\Windows" + L'\0';
    auto exe = dir + L"\\extract.exe";
    WSADATA data;
    if (WSAStartup(MAKEWORD(2, 2), &data)) return 40;
    auto listener = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    auto control = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    sockaddr_in local{};
    local.sin_family = AF_INET;
    local.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    auto addr = reinterpret_cast<sockaddr *>(&local);
    int len = sizeof local;
    if (bind(listener, addr, len) || listen(listener, 4) || getsockname(listener, addr, &len) ||
        connect(control, addr, len)) return 41;
    auto accepted = accept(listener, nullptr, nullptr);
    if (accepted == INVALID_SOCKET) return 42;
    closesocket(accepted);
    closesocket(control);
    auto spawn = [&](bool probe) -> DWORD {
        PROCESS_INFORMATION process{};
        std::wstring cmd = L"extract.exe " + std::to_wstring(ntohs(local.sin_port)) + (probe ? L" probe" : L"");
        if (!CreateProcessW(exe.c_str(), cmd.data(), nullptr, nullptr, TRUE,
                        EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                        env.data(), dir.c_str(), &si.StartupInfo, &process)) return 100000 + GetLastError();
        DWORD code;
        if (WaitForSingleObject(process.hProcess, 900000) != WAIT_OBJECT_0 ||
            !GetExitCodeProcess(process.hProcess, &code)) return 17;
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        fd_set read;
        FD_ZERO(&read);
        FD_SET(listener, &read);
        timeval now{};
        if (select(0, &read, nullptr, nullptr, &now) != 0) return 43;
        return code;
    };
    // Positive control for the file ACL; test WFP even if LPAC prevents Winsock initialization.
    if (auto code = spawn(true)) return code;
    if (!UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                                   &lpac, sizeof lpac, nullptr, nullptr)) return 18;
    return spawn(false);
}
