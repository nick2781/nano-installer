import { copyFile, cp, mkdir, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("../", import.meta.url));
const docs = join(site, "dist");
const artifact = join(site, "dist-pages");
const index = await readFile(join(docs, "index.html"), "utf8");
const docsUrl = new URL(index.match(/<link\s+rel="canonical"\s+href="([^"]+)"/)?.[1] ?? "");
const homepage = await readFile(join(site, "pages-home.html"), "utf8");
const homepageUrl = new URL("../", docsUrl).href;

await rm(artifact, { recursive: true, force: true });
await cp(docs, join(artifact, "docs"), { recursive: true });
await writeFile(join(artifact, "index.html"), homepage.replace("{{homepageUrl}}", homepageUrl));
await Promise.all([
  cp(join(docs, ".well-known"), join(artifact, ".well-known"), { recursive: true }),
  copyFile(join(docs, "404.html"), join(artifact, "404.html")),
  copyFile(join(docs, "robots.txt"), join(artifact, "robots.txt")),
]);

// Each previously published page keeps its old address. Rendered HTML moves
// readers to /docs and retains anchors. Raw Markdown and index files stay
// available to clients that cannot follow an HTML redirect.
for (const file of await readdir(docs, { recursive: true, withFileTypes: true })) {
  if (!file.isFile()) continue;
  const path = relative(docs, join(file.parentPath, file.name)).split(sep).join("/");
  const isPage = path.endsWith("/index.html");
  const isText = /(?:^|\/)(?:index\.mdx?|llms(?:-full)?\.txt|sitemap(?:-index)?\.xml)$/.test(path);
  if (!isPage && !isText) continue;

  const legacyFile = join(artifact, path);
  await mkdir(dirname(legacyFile), { recursive: true });
  if (isText) {
    await copyFile(join(docs, path), legacyFile);
    continue;
  }

  const pagePath = path.slice(0, -"index.html".length);
  const target = new URL(pagePath.split("/").map(encodeURIComponent).join("/"), docsUrl).href;
  await writeFile(legacyFile, `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Documentation moved</title>
  <meta name="robots" content="noindex">
  <meta http-equiv="refresh" content="0;url=${target}">
  <link rel="canonical" href="${target}">
</head>
<body>
  <a href="${target}">Continue to the documentation</a>
  <script>
    const target = new URL(document.querySelector("a").href);
    target.search = location.search;
    target.hash = location.hash;
    location.replace(target);
  </script>
</body>
</html>
`);
}
