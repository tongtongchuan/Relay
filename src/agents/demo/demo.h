#pragma once
#include "agents/agent.h"
#include <QTimer>

class Demo final : public Agent {
    Q_OBJECT
public:
    explicit Demo(QString agent, QString examplePatch = {}, QObject *parent = nullptr);
    void start(const Turn &turn) override;
    void interrupt() override;
    void decide(bool accept) override;
    static QVariantMap testRequest();

private:
    void stream(const QString &text);
    QTimer timer;
    QString name;
    QString patch;
    QString answer;
    int offset = 0;
};
