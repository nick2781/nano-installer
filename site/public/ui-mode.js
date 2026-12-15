(() => {
  if (window.__nanoApplyColorMode) {
    window.__nanoApplyColorMode();
    return;
  }

  const key = "ui-mode";
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const selector = "[data-site-theme]";
  const modes = {
    system: { next: "light", icon: "desktop_windows", en: "System", zh: "跟随系统" },
    light: { next: "dark", icon: "light_mode", en: "Light", zh: "浅色主题" },
    dark: { next: "system", icon: "dark_mode", en: "Dark", zh: "深色主题" },
  };

  function readPreference() {
    try {
      const saved = localStorage.getItem(key);
      return saved === "light" || saved === "dark" ? saved : "system";
    } catch {
      return "system";
    }
  }

  let preference = readPreference();

  function apply() {
    const dark = preference === "dark" || (preference === "system" && media.matches);
    const root = document.documentElement;
    if (dark) root.setAttribute("data-mode", "dark");
    else root.removeAttribute("data-mode");
    root.style.colorScheme = dark ? "dark" : "light";

    const current = modes[preference];
    const next = modes[current.next];
    const label = root.lang === "zh-CN"
      ? `当前为${current.zh}。切换为${next.zh}`
      : `${current.en} theme. Switch to ${next.en}`;
    document.querySelectorAll(selector).forEach((control) => {
      control.setAttribute("data-theme-mode", preference);
      control.setAttribute("data-tooltip", label);
      control.setAttribute("aria-label", label);
      const icon = control.querySelector(".site-nav-icon");
      if (icon) icon.textContent = current.icon;
    });
  }

  window.__nanoApplyColorMode = apply;
  apply();
  document.addEventListener("DOMContentLoaded", apply, { once: true });
  document.addEventListener("astro:after-swap", apply);
  window.addEventListener("pageshow", (event) => {
    if (!event.persisted) return;
    preference = readPreference();
    apply();
  });
  media.addEventListener("change", apply);
  window.addEventListener("storage", (event) => {
    if (event.key !== key && event.key !== null) return;
    preference = readPreference();
    apply();
  });

  document.addEventListener("click", (event) => {
    if (!(event.target instanceof Element) || !event.target.closest(selector)) return;
    const next = modes[preference].next;
    preference = next;
    try {
      if (next === "system") localStorage.removeItem(key);
      else localStorage.setItem(key, next);
    } catch {
      // The current page can still use the preference when storage is blocked.
    }
    apply();
  });
})();
