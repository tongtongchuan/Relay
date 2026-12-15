#pragma once

#include "app/ui.h"

#include <QSignalSpy>
#include <QTest>

struct WorkbenchWindow {
    QQmlApplicationEngine engine;
    QSignalSpy warnings{&engine, &QQmlEngine::warnings};

    QQuickWindow *open(Workbench &desk, Language &language, QSize size = {}) {
        loadUi(engine, desk, language);
        const auto roots = engine.rootObjects();
        auto *win = roots.size() == 1 ? qobject_cast<QQuickWindow *>(roots.first()) : nullptr;
        if (!win)
            return nullptr;
        if (size.isValid())
            win->resize(size);
        return QTest::qWaitForWindowExposed(win) ? win : nullptr;
    }
};
