#if defined(_WIN32) && !defined(_WIN32_WINNT)
#define _WIN32_WINNT 0x0A00
#endif
#include "taskprocess.h"

#ifdef Q_OS_WIN
#include <windows.h>
#include <cstddef>
#include <system_error>

// Assign the process at creation, before a launcher can spawn any children.
// Keep the attribute list and its handle storage alive through CreateProcess.
struct TaskProcess::Job {
    HANDLE handle = CreateJobObjectW(nullptr, nullptr);
    STARTUPINFOEXW startup{};
    std::unique_ptr<std::byte[]> storage;

    ~Job() {
        if (startup.lpAttributeList)
            DeleteProcThreadAttributeList(startup.lpAttributeList);
        if (handle)
            CloseHandle(handle);
    }

    bool prepare() {
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if (!handle || !SetInformationJobObject(handle, JobObjectExtendedLimitInformation, &limits, sizeof(limits)))
            return false;
        SIZE_T bytes = 0;
        InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes);
        if (!bytes)
            return false;
        storage = std::make_unique<std::byte[]>(bytes);
        auto list = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.get());
        if (!InitializeProcThreadAttributeList(list, 1, 0, &bytes))
            return false;
        startup.lpAttributeList = list;
        return UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_JOB_LIST,
                                         &handle, sizeof(handle), nullptr, nullptr);
    }
};

#elif defined(Q_OS_UNIX)
#include <cerrno>
#include <csignal>
#include <unistd.h>
#include <utility>
#endif

TaskProcess::TaskProcess() {
#ifdef Q_OS_WIN
    setCreateProcessArgumentsModifier([this](CreateProcessArguments *args) {
        auto &startup = job->startup;
        startup.StartupInfo = *args->startupInfo;
        startup.StartupInfo.cb = sizeof(startup);
        args->startupInfo = &startup.StartupInfo;
        args->flags |= EXTENDED_STARTUPINFO_PRESENT;
    });
    connect(this, &QProcess::stateChanged, this, [this](ProcessState state) {
        if (state == NotRunning)
            job.reset();
    });
#elif defined(Q_OS_UNIX)
    setUnixProcessParameters(UnixProcessFlag::CreateNewSession);
    connect(this, &QProcess::started, this, [this] { group = processId(); });
    connect(this, &QProcess::finished, this, [this] {
        // A wrapper may exit on EOF and leave its workers running. Forget the
        // group immediately, and never target a PID reused by a new leader.
        const auto id = pid_t(std::exchange(group, 0));
        if (id > 1 && ::getpgid(id) == -1 && errno == ESRCH)
            ::kill(-id, SIGKILL);
    });
#endif
}

TaskProcess::~TaskProcess() {
    if (state() != NotRunning) {
        killTree();
        waitForFinished(1500);
    }
    disconnect(this, nullptr, this, nullptr);
}

void TaskProcess::start(const QString &program, const QStringList &args, OpenMode mode) {
    if (state() != NotRunning)
        return;
#ifdef Q_OS_WIN
    job = std::make_unique<Job>();
    if (!job->prepare()) {
        const auto error = GetLastError();
        job.reset();
        setErrorString(QString::fromLocal8Bit(std::system_category().message(int(error)).c_str()));
        emit errorOccurred(FailedToStart);
        return;
    }
#endif
    QProcess::start(program, args, mode);
}

void TaskProcess::killTree() {
    if (state() == NotRunning)
        return;
#ifdef Q_OS_WIN
    if (job && TerminateJobObject(job->handle, 1))
        return;
#elif defined(Q_OS_UNIX)
    if (group > 1 && ::kill(-pid_t(group), SIGKILL) == 0)
        return;
#endif
    // Startup can still be pending when the owner is destroyed.
    QProcess::kill();
}
