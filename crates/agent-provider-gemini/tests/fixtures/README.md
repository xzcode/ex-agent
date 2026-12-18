# Gemini offline fixtures

Synthetic, sanitized examples of the documented Gemini `streamGenerateContent?alt=sse` shape. They are not recordings from a live account. Signature strings are deliberately fictional and must never be sent to a live endpoint.

- `tool.sse`: incremental thought summary, complete function call, a separate terminal event, cumulative usage.
- `final.sse`: UTF-8 text chunks and a signature on an empty text Part.
- `truncated.sse`: a complete-looking function call without a terminal finish reason; no execution is allowed.
- `blocked.sse`: prompt blocking without candidates.

Documentation: [REST streaming](https://aistudio.google.com/api-reference/generate-content/stream-generate-content), [signature preservation](https://docs.cloud.google.com/gemini/platform/models/capabilities/thinking/thought-signatures?hl=en).
