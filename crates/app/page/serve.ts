import { build, preview } from "vite";

/**
 * Builds the page and serves it at a port that is free, for as long as this program runs. The tests never see an older
 * page that way, or that of another copy of the repo. Two runs in the same copy would share the page that was built last.
 */
export async function serve() {
  await build({ logLevel: "warn" });
  const server = await preview({ preview: { port: 0 } });
  return { address: server.resolvedUrls!.local[0]!, close: () => server.close() };
}

/** Playwright calls this before the tests, and what it returns after them. */
export default async function forTheTests() {
  const { address, close } = await serve();
  process.env.STAR_LINE_PAGE = address;
  return close;
}
