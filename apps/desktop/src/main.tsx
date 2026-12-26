import React from "react";
import ReactDOM from "react-dom/client";
import "./styles/tokens.css";
import App from "./App";

const windowParam = new URLSearchParams(window.location.search).get("window");
if (windowParam === "notch" || windowParam === "tray" || windowParam === "settings") {
  document.documentElement.setAttribute("data-window", windowParam);
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
