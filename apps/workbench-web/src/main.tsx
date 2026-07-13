import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { captureWorkbenchToken } from "./api/client";
import { App } from "./App";
import "./styles/tokens.css";
import "./styles/app.css";
import "./styles/execution.css";

captureWorkbenchToken();

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>
);
