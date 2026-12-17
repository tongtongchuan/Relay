#include "AppServerRpc.h"

#include <QJsonArray>
#include <QStringDecoder>
#include <yyjson.h>

#include <limits>
#include <memory>

namespace relay {
namespace {

QString string(yyjson_val *value)
{
    // Inside a JSON string, a leading U+FEFF is part of the key or value.
    QStringDecoder decoder(QStringDecoder::Utf8, QStringDecoder::Flag::ConvertInitialBom);
    return decoder.decode(QByteArrayView(yyjson_get_str(value), qsizetype(yyjson_get_len(value))));
}

bool signedInteger(yyjson_val *value)
{
    return yyjson_is_sint(value)
        || (yyjson_is_uint(value) && yyjson_get_uint(value) <= std::numeric_limits<qint64>::max());
}

// Convert the decoded tree once. Bound recursion and reject ambiguous duplicate keys.
QJsonValue copyValue(yyjson_val *value, int depth = 0)
{
    if (depth > 128)
        return QJsonValue::Undefined;
    size_t i, count;
    yyjson_val *key, *child;
    switch (yyjson_get_type(value)) {
    case YYJSON_TYPE_OBJ: {
        QJsonObject result;
        yyjson_obj_foreach(value, i, count, key, child) {
            const auto name = string(key);
            const auto data = copyValue(child, depth + 1);
            if (data.isUndefined() || result.contains(name))
                return QJsonValue::Undefined;
            result.insert(name, data);
        }
        return result;
    }
    case YYJSON_TYPE_ARR: {
        QJsonArray result;
        yyjson_arr_foreach(value, i, count, child) {
            const auto data = copyValue(child, depth + 1);
            if (data.isUndefined())
                return QJsonValue::Undefined;
            result.append(data);
        }
        return result;
    }
    case YYJSON_TYPE_STR:
        return string(value);
    case YYJSON_TYPE_BOOL:
        return yyjson_get_bool(value);
    case YYJSON_TYPE_NUM:
        if (signedInteger(value))
            return qint64(yyjson_get_sint(value));
        return yyjson_get_num(value);
    default:
        return QJsonValue::Null;
    }
}

} // namespace

void AppServerRpc::receiveLine(const QByteArray &line)
{
    const std::unique_ptr<yyjson_doc, decltype(&yyjson_doc_free)> doc(
        yyjson_read(line.constData(), size_t(line.size()), YYJSON_READ_NOFLAG), yyjson_doc_free);
    auto *root = yyjson_doc_get_root(doc.get());
    if (!yyjson_is_obj(root)) {
        emit invalidJson();
        return;
    }
    // A floating point token can round to a pending integer ID in QJsonValue.
    for (auto *field : {yyjson_obj_get(root, "id"),
                        yyjson_obj_get(yyjson_obj_get(root, "error"), "code"),
                        yyjson_obj_get(yyjson_obj_get(root, "params"), "requestId")}) {
        if (yyjson_is_num(field) && !signedInteger(field)) {
            emit invalidMessage();
            return;
        }
    }
    const auto message = copyValue(root);
    if (!message.isObject())
        emit invalidJson();
    else
        receive(message.toObject());
}

} // namespace relay
