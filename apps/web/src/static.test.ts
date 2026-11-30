import { describe, expect, it } from "vitest";
import { staticKey } from "./api";

// Same vectors as scripts/static-demo/snapshot.py's static_key.
describe("staticKey", () => {
  it("matches the snapshot script", () => {
    expect(staticKey("/capabilities")).toBe("6f4775901e91052a");
    expect(staticKey("/sessions?limit=50")).toBe("ec7cd5b3b9287241");
  });
});
