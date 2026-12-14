#pragma once

#include "language.h"
#include "viewmodels/workbench.h"
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQuickWindow>

void setupUi();
void loadUi(QQmlApplicationEngine &engine, Workbench &desk, Language &language);
void restoreLayout(QQuickWindow &window);
void saveLayout(const QQuickWindow &window);
