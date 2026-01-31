import { AnimatePresence } from "motion/react";
import { ThemeProvider } from "next-themes";
import { Route, Switch, useLocation } from "wouter";
import IndexPage from "./pages/index";
import SettingsPage from "./pages/settings";
import "./styles/index.css";

function App() {
  const [location] = useLocation();

  return (
    <ThemeProvider attribute="class" defaultTheme="system" enableSystem>
      <AnimatePresence mode="wait">
        <Switch key={location} location={location}>
          <Route component={IndexPage} path="/" />
          <Route component={SettingsPage} path="/settings" />
        </Switch>
      </AnimatePresence>
    </ThemeProvider>
  );
}

export default App;
