# License Star Line under GPL-3.0-or-later

Star Line's own code is GPL-3.0-or-later. The GPL keeps every shared fork open, and it lets us combine with, and borrow from, the projects closest to ours: Siril (GPL-3.0-or-later), darktable (GPL-3.0) and Exiv2 (GPL-2.0-or-later).

## Considered options

- **MPL-2.0:** allows closed add-ons and suits the Mac App Store's terms better. Rejected because keeping forks open matters more to us than a store release.

## Consequences

- The app is distributed as a direct download. A Mac App Store release isn't planned: the [FSF holds](https://www.fsf.org/blogs/licensing/more-about-the-app-store-gpl-enforcement) that Apple's terms conflict with the GPL.
- Bundled code, model weights and fonts need terms that allow shipping them with a GPL-3.0 app. GPL-2.0-only code and non-commercial model weights are out.
- Changing the licence later needs every contributor's agreement.
