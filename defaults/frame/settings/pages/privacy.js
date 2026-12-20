export const privacyPage = {
  privacy(t) {
    return this.group(t, "Usage data", [
      this.row(t, "Share anonymous usage data", "This build keeps usage telemetry off.",
        this.toggle(t, "st-telemetry", false)),
    ]);
  },
};
