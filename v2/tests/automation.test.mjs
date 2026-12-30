import { test } from "node:test";
import assert from "node:assert/strict";
import { guide } from "../guide.mjs";
test("system automation uses isolated scheduler names and treats targets as data", () => {
  const base = {
    executable: "/app dir/runnerctl",
    userData: "/data/&",
    target: "O'Neil $foo %i",
    scope: "folder",
    time: "09:12",
  };
  for (const platform of ["macos", "windows", "linux"]) {
    if (platform === "windows")
      assert.throws(() => guide({ ...base, platform, target: "name’" }));
    const spec = guide({ ...base, platform });
    assert.match(spec.install, /--run-folder/);
    assert.match(spec.run, /--user-data/);
    assert.doesNotMatch(
      spec.install,
      /com\.siterunner\.daily|Site Runner Daily/,
    );
    assert.throws(() => guide({ ...base, platform, target: "bad\npath" }));
    assert.throws(() => guide({ ...base, platform, time: "25:00" }));
    assert.match(guide({ ...base, platform, scope: "due" }).run, /--run-due/);
    if (platform === "windows") assert.match(spec.install, /O''Neil/);
    if (platform === "macos") assert.match(spec.install, /&amp;/);
    if (platform === "linux") assert.ok(spec.install.includes("$$foo %%i"));
  }
});
