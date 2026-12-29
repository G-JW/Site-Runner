import { createServer } from "node:http";
import { once } from "node:events";

export async function lab() {
  const state = {
    day: "2026-12-29",
    writes: [],
    awards: [],
    messages: [],
    status: 200,
    disconnect: false,
    loggedIn: false,
  };
  const completed = new Set(["done/" + state.day]);
  const server = createServer(async (req, res) => {
    const [, site, route] = req.url.split("/");
    if (site === "proxy") {
      let body = "";
      req.setEncoding("utf8");
      for await (const chunk of req) body += chunk;
      state.messages.push({ path: req.url, body });
      res.writeHead(state.status).end("{}");
      return;
    }
    const key = site + "/" + state.day;
    const logged = site !== "login" || state.loggedIn;
    if (route === "check" && req.method === "POST") {
      state.writes.push(key);
      if (!logged) return res.writeHead(401).end();
      if (completed.has(key)) return res.writeHead(409).end();
      completed.add(key);
      state.awards.push(key);
      if (state.disconnect) return res.destroy();
      return res.end("ok");
    }
    if (route === "state")
      return res.end(
        JSON.stringify({ logged, done: completed.has(key), day: state.day }),
      );
    res.setHeader("Content-Type", "text/html;charset=utf-8");
    res.end(
      '<main data-day="' +
        state.day +
        '">' +
        (!logged
          ? "<form>请登录</form>"
          : completed.has(key)
            ? "<p>今日已签到</p>"
            : `<button onclick="this.disabled=true;fetch('check',{method:'POST'}).then(r=>{if(r.ok)location.reload()})">签到</button>`) +
        "</main>",
    );
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return Object.assign(state, {
    url: "http://127.0.0.1:" + server.address().port,
    close: () => server.close(),
  });
}
