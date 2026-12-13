import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { applyTypographyPrefs, loadTypographyPrefs } from "./lib/typography";

applyTypographyPrefs(loadTypographyPrefs());

const app = mount(App, {
  target: document.getElementById("app")!,
});

export default app;
