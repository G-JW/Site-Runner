// Only injected in the isolated --smoke --calendar database.
// Include IPC and layout in every observation, even when the window is hidden.
(async () => {
  const samples = [];
  const drawn = () =>
    new Promise((resolve) =>
      document.addEventListener("day-drawn", (e) => resolve(e.detail), {
        once: true,
      }),
    );
  try {
    const initial = drawn();
    select("2000-01-01");
    if ((await initial) !== "2000-01-01") throw Error();
    for (let i = 1; i <= 100; i++) {
      const updated = drawn();
      const start = performance.now();
      document.getElementById("next").click();
      const key = await updated;
      const expected = new Date(Date.UTC(2000, i, 1))
        .toISOString()
        .slice(0, 10);
      const picked = document.querySelector("#grid .picked");
      const summary = document.querySelector("#summary h1");
      if (
        key !== expected ||
        picked?.dataset.date !== key ||
        !summary?.textContent.includes("25/25") ||
        summary.getBoundingClientRect().height <= 0
      )
        throw Error();
      samples.push(performance.now() - start);
    }
  } finally {
    await window.__TAURI__.core.invoke("calendar_probe", { samples });
  }
})();
