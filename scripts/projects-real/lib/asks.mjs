// A question asked in plain text, anywhere in a message: the same rule on every side.

/** The first sentence that asks something, anywhere in `text` (outside code and quotes); none: "". */
export function asksInText(text) {
  const plain = String(text ?? "").replace(/```[\s\S]*?```/g, " ").replace(/`[^`]*`/g, " ").replace(/"[^"\n]*"|“[^”\n]*”/g, " ");
  return plain.split(/(?<=[.!?])\s+|\n+/).find((s) => /\?\s*$/.test(s.trim()) && /[a-z]/i.test(s))?.trim() ?? "";
}
