import { createRoot } from "react-dom/client";
import { installBrowserGuards } from "./app/browser";
import { App } from "./ui/App";
import "./style.css";

installBrowserGuards(import.meta.env.DEV);
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
