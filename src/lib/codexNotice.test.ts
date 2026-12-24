import { describe, expect, it } from "vitest";

import { translate } from "../i18n";
import { codexNotice } from "./codexNotice";

const inEnglish = (message: string) => codexNotice(message, (key, vars) => translate("en", key, vars));
const inChinese = (message: string) => codexNotice(message, (key, vars) => translate("zhCn", key, vars));

describe("codexNotice", () => {
  it.each([
    ["Reconnecting... waiting for network (retrying)", "No connection. Trying again…", "网络不通，正在重试…"],
    ["Reconnecting... 2/5 (retrying)", "Connection lost. Trying again (2/5)…", "连接中断，正在重试（2/5）…"],
    [
      "stream disconnected before completion: error sending request",
      "The connection was lost before the answer was complete: error sending request",
      "回答还没完成，连接就断开了：error sending request",
    ],
  ])("translates %s", (message, english, chinese) => {
    expect(inEnglish(message)).toBe(english);
    expect(inChinese(message)).toBe(chinese);
  });

  it("shows everything else as it is", () => {
    for (const message of ["unexpected status 401 Unauthorized: Missing bearer", "Reconnecting...", ""]) {
      expect(inChinese(message)).toBe(message);
    }
  });
});
