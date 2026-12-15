(() => {
  const url = new URL(location.href);
  const language = document.querySelector("a[data-site-language]");
  if (!(language instanceof HTMLAnchorElement)) return;

  const chinese = url.searchParams.get("lang") === "zh-CN";
  if (chinese) {
    document.documentElement.lang = "zh-CN";
    document.querySelectorAll("[data-zh]").forEach((element) => {
      element.textContent = element.getAttribute("data-zh");
    });
    document.querySelectorAll("[data-zh-label]").forEach((element) => {
      element.setAttribute("aria-label", element.getAttribute("data-zh-label") ?? "");
    });
    document.querySelectorAll("img[data-zh-src][data-zh-alt]").forEach((image) => {
      image.src = image.dataset.zhSrc;
      image.alt = image.dataset.zhAlt;
    });
    document.querySelectorAll('a[href^="./docs/"]').forEach((link) => {
      const path = link.getAttribute("href").slice("./docs/".length);
      link.setAttribute("href", `./docs/zh-CN/${path}`);
    });
    document.querySelector(".brand")?.setAttribute("href", "./?lang=zh-CN");
    document.querySelector('meta[name="description"]')?.setAttribute(
      "content",
      "Nano Installer 用声明式项目构建 Windows 原生安装程序、卸载程序和增量更新包。",
    );
  }

  if (chinese) url.searchParams.delete("lang");
  else url.searchParams.set("lang", "zh-CN");
  const label = chinese ? "切换到英文" : "Switch to Simplified Chinese";
  language.href = url.href;
  language.hreflang = chinese ? "en" : "zh-CN";
  language.dataset.tooltip = label;
  language.setAttribute("aria-label", label);
})();
