# Integrations

## Web research (optional)
AYO needs a search server; it does not scrape search engines. Run SearXNG yourself (e.g. a local instance with `search.formats: [html, json]`
enabled in `settings.yml`) and put its URL in **Integrations → Search server URL**. Pages are fetched with an SSRF-safe fetcher (public addresses
only, redirects re-checked, 2 MB cap). Answers cite numbered sources; citations that do not exist are flagged. Without a server the feature says so.

## Gmail (optional, read-only)
1. Google Cloud Console → create a project → enable the **Gmail API**.
2. OAuth consent screen: External, add yourself as a test user, add scope `.../auth/gmail.readonly` only.
3. Credentials → **OAuth client ID → Desktop app**. Copy the client id (and secret).
4. **Integrations → Gmail**: paste, press Connect. Your browser opens; AYO listens on `127.0.0.1` (random port) for the redirect, checks `state`,
   and uses PKCE. Tokens are stored in the system keyring. **Disconnect** revokes the token at Google and deletes it locally.
AYO requests `gmail.readonly` only and refuses a grant that is broader. It has no code to send, delete or archive mail. An email is sent to the AI
provider only when you press Summarize / Extract tasks on that message.
