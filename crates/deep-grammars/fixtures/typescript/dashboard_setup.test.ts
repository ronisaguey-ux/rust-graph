describe("run", () => {
  function setup(env: Record<string, string | undefined> = ENV) {
    const bodies: string[] = [];
    const written: { path: string; content: string }[] = [];
    const opened: string[] = [];
    const fetchFn = (async (_url: string | URL | Request, init?: RequestInit) => {
      const sql = String(init?.body);
      bodies.push(sql);
      let rows: Record<string, unknown>[] = [{ day: "2026-10-26 00:00:00", value: "http", instances: "3" }];
      if (sql.includes("AS first_day")) rows = [install("2026-10-20", "2026-10-26", ACTIVE), install("2026-10-22", "2026-10-26", ACTIVE)];
      if (sql.startsWith("SELECT days")) rows = [{ days: "7", installs: "2" }];
      return new Response(JSON.stringify({ data: rows }));
    }) as typeof fetch;
    const options = {
      argv: ["--out", "/tmp/out.html"],
      env,
      fetch: fetchFn,
      now: () => NOW,
      writeFile: async (path: string, content: string) => void written.push({ path, content }),
      open: (path: string) => void opened.push(path),
      print: () => {},
    };
    return { options, bodies, written, opened };
  }
});
