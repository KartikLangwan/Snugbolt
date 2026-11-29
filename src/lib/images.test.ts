import { describe, expect, it } from "vitest";
import { fitSize, imageMarkers, splitImages, withImages } from "./images";

describe("picture markers", () => {
  it("round-trips text and pictures", () => {
    const c = withImages("what is this?", ["a.jpg", "b.png"]);
    expect(c).toBe("what is this?\n[[image: a.jpg]]\n[[image: b.png]]");
    expect(splitImages(c)).toEqual({ text: "what is this?", images: ["a.jpg", "b.png"] });
    expect(imageMarkers(c)).toBe("[[image: a.jpg]]\n[[image: b.png]]");
  });
  it("ignores marker-like text with bad names", () => {
    expect(splitImages("[[image: ../../etc/passwd]]").images).toEqual([]);
  });
  it("a picture with no text has empty text", () => {
    expect(splitImages(withImages("", ["x.jpg"]))).toEqual({ text: "", images: ["x.jpg"] });
  });
});

describe("fitSize", () => {
  it("shrinks the longest side and keeps the ratio", () => {
    expect(fitSize(4000, 2000)).toEqual({ w: 1024, h: 512 });
    expect(fitSize(1000, 3000, 1000)).toEqual({ w: 333, h: 1000 });
  });
  it("never enlarges", () => {
    expect(fitSize(300, 200)).toEqual({ w: 300, h: 200 });
  });
});
