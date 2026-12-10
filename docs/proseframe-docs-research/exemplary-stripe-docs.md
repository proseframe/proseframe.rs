# What Proseframe can borrow from Stripe's docs

This report reads docs.stripe.com as writing and information design, for a library whose docs are plain markdown pages with a side nav.

I read 12 Stripe pages through their markdown form (the `.md` version of each URL). That form drops the sidebar, the language switcher, and the right-hand code pane, so claims about layout come from Stripe's own Markdoc post, not from the pages. Word counts are my rounded estimates, good to about 20 percent. Pages I read are listed under Sources.

## 1. Page template

Every page I read has the same skeleton. A title, then one sentence that promises an outcome, then a short paragraph of what and why, then the body in sections, then a "See also" list.

The promise sentences are plain and short:

| Page | Promise sentence |
|---|---|
| Accept a payment | "Securely accept payments online." |
| Webhooks | "Listen for events from Stripe on your webhook endpoint so your integration can automatically trigger reactions." |
| Upgrades | "Upgrade your integration to the latest API version." |
| Rate limits | "Learn about API rate limits and how to work with them." |
| Lifecycle | "Learn about the lifecycle of Payment and Setup Intents." |

Task titles lead with a verb ("Accept a payment", "Upgrade your integration"). Concept titles are noun phrases ("Rate limits", "Versioning"). The promise is one sentence under 25 words, with no adjectives that sell.

The page after the promise says what the thing is and why a reader would want it, then points at the steps. The webhooks page spends three short paragraphs on this, then "Complete the steps below to start receiving webhook events in your app."

| Kind | Page | Prose words | Code |
|---|---|---|---|
| Quickstart | Build a checkout page | about 1,000 for one language path (6,500 across all variants) | not in the mirror |
| Integration guide | Webhooks | about 4,500 | about 1,000 words, two languages plus curl |
| Concept | The Payment Intents API | about 1,100 | about 100 |
| How it works | How Payment Intents and Setup Intents work | about 650, mostly one six-row state table | none |
| API reference | Create a PaymentIntent | about 70 of intro, then parameter entries | one request, one 30-line response |
| Migration | Upgrade your integration | about 1,300 | about 300 |
| Limits | Rate limits | about 1,500, half of it tables | one line |
| Policy | Product release phases | about 200, one table | none |

Accept a payment, the best-known page, is a hub in the mirror. It lists its variants by URL parameter (hosted page, embedded page, Elements, iOS, Android, React Native) and carries no steps itself.

How pages end differs by kind. Guides end with a test step and a "See also" list of three to five links. The quickstart ends with "Try it out", a three-row table of test card numbers and outcomes, and a "Congratulations!" paragraph that names the next customizations. Reference entries end with one line, "Returns a PaymentIntent object."

## 2. Progressive disclosure

The main path of the checkout quickstart is about 20 steps with 25 to 60 words each, then a test step. Each step has a verb heading, one to three sentences, and its code.

Detail goes after the path, in three ways.

- A "Congratulations!" section lists follow-ups (tax, saved cards, localized currencies), each a heading plus a step or two. Nothing extra interrupts the main path.
- Optional material gets "Optional:" in its heading and sits after the working integration. On the webhooks page, Connect and Organizations are optional sections placed after testing and debugging.
- Reference pages collapse nested parameters and link to a `?query=<name>` view. Explanatory material lives on a concept page that the reference links to.

Stripe's tabs, collapsibles, and language switchers do the rest in the rendered site. A markdown tree has none of them, so its disclosure comes from ordering and from splitting pages. Stripe does not escape length that way either. The webhooks page is about 5,000 words, and "Verify signatures manually" is a long subsection. The short path works because the steps are short, not because the page is.

## 3. Code samples

Prose in front of a sample says what the code does in a sentence or two and names the one thing to change. Steps are not code-only and not prose-only. The webhooks handler step lists three requirements as bullets, then shows the example.

Placeholders are visibly fake and say where the real value lives. Seen in the pages:

- `<<YOUR_SECRET_KEY>>` in request samples.
- `whsec_...` for a signing secret, with a comment above it saying where to find the real one: "If you're testing with the CLI, run 'stripe listen' to find the secret key".
- `https://<your-website>/<your-webhook-endpoint>` for a URL shape, followed by a worked example with `example.com`.
- Example IDs shaped like real ones, such as `pi_1DlIVK2eZvKYlo2CW4yj5l2C`.

Setup is not repeated. The quickstart installs the library once, in the first step. Later steps assume it.

The Payment Intents page repeats a four-line curl for each feature (`amount`, `currency`, then one new line). The new line is always last. Repetition costs four lines, and each sample runs alone.

Safety notes sit where the mistake happens. "Don't manipulate the raw body request" is a block quote directly above the handler example, with a heading that names the mistake.

Stripe's Larry Ullman said in a 2018 Write the Docs talk that he maintained about 150 examples in 8 languages, and that his team generated and tested them. I know this from a recap, not the talk itself.

## 4. Voice and sentence style

Stripe writes to "you", in the present tense, with contractions. "We" is rare and mostly attached to a recommendation. Stripe also appears in the third person where it describes behavior.

- Requirements use "must" with the object that triggers it. "Registered webhook endpoints must be publicly accessible HTTPS URLs." Plain, and the reader knows what fails.
- Limits are numbers. "You can register up to 16 event destinations with Stripe."
- A prohibition carries its reason, in the next sentence: "Don't use a tolerance value of `0`. Using a tolerance value of `0` disables the recency check entirely." The command is short, the reason is a full sentence.
- Behavior the reader cannot rely on is stated as a flat fact: "Stripe doesn't guarantee the delivery of events in the order that they're generated."

Sentences are mostly 15 to 25 words and paragraphs one to four sentences. Terms get a gloss on first use. The mirror shows the definition in brackets after the term, which the rendered site presents as a tooltip.

Marketing mostly stays out. It leaks in the reference. Some payment-method descriptions repeat vendor copy ("lets hundreds of millions of Amazon customers pay their way, every day"), and several read only "X is a payment method." The concept page lists "No double charges" as an advantage. These are the weakest lines I read, and they are the lines that say least.

## 5. Reference writing

A parameter is its name, then type and required or optional, then one or two sentences. The first sentence says what it does. Examples, all from Create a PaymentIntent:

- `currency` (enum, required): "Three-letter ISO currency code, in lowercase. Must be a supported currency." Format first, constraint second.
- `confirm` (boolean, optional): "Set to `true` to attempt to confirm this PaymentIntent immediately. This parameter defaults to `false`." The default is a sentence of its own.
- `return_url`: ends with "This parameter can only be used with `confirm=true`." Constraints that cross parameters sit on the parameter that has them.
- `payment_method_configuration`: "The maximum length is 100 characters." A limit is a flat sentence.

Boolean parameters begin "Set to `true` to ...". ID parameters begin "ID of the ...". Enums list each value with one line, and the default value starts its line with "(Default)". The whole entry begins "Creates a PaymentIntent object." and ends "Returns a PaymentIntent object."

## 6. Honesty and limits

- Release phases are defined once, in a table with columns for access, completeness, expected changes, and support. Preview, private preview, and general availability each say whether breaking changes are expected. The page notes that "Preview" was formerly called "beta".
- Deprecation is said in one place with the replacement: "Workbench replaces the existing Developers Dashboard." The next sentence says the old one still works and which to prefer.
- Version differences sit on the sentence they change. In the lifecycle table, a block labeled "API changes" says versions before 2019-02-11 use `requires_source` instead of `requires_payment_method`.
- A heading can say "Unsupported". Under it, each bullet says "You can't ..." then "Instead, ...".
- A discouraged practice gets its reason and an alternative. "We generally discourage this practice because API limits are lower in a sandbox" opens the load-testing section, followed by what to do instead.
- The versioning page states its own policy as dates and counts. New versions monthly with no breaking changes, a major release twice a year.

## 7. Navigation

I did not see the rendered sidebar, so I cannot count its sections. What I did read is the routing. The docs home gives nine task links in three rows ("Accept payments online", "Sell subscriptions", "Set up your development environment"), then "Browse by product" with seven groups and about 27 products. The Get started page has three sections (Start building, Common use cases, More resources), each a link plus a one-line description.

A reader finds "how do I do X" by task first and product second. Link text on those pages names the goal, not the feature.

Transferable to a markdown tree: task-first links on the index, a one-line description beside each link, hub pages that list variants by reader situation, "See also" lists, and consistent heading verbs so the sidebar reads as a list of tasks.

Not transferable: language tabs, API keys inserted into samples, a live preview beside the steps, tooltip glosses, and collapsible nested parameters. Substitutes are separate pages per front end (Proseframe already splits gpui.md, egui.md, and other-frameworks.md), a gloss in parentheses on first use, and nested lists for nested parameters.

## 8. Public commentary

- Stripe's Markdoc post says the legacy docs platform mixed HTML, Markdown, Ruby, and helpers until "Content authoring effectively became software development." Markdoc keeps content as data, left out loops and variable assignment on purpose, and validates internal links and structure in CI.
- Dave Nunez, then Stripe's documentation manager, told Slab that Stripe publishes sample documents rather than fill-in templates, reviews important docs the way code is reviewed, and replaces text with diagrams where it can. He added: "From leadership on down, we default to writing." Mintlify adds that documentation appears on engineering career ladders. Mintlify sells docs tooling, so I weigh its framing lightly.
- The KnowledgeOwl recap of Ullman's talk says Stripe hires technical writers partly by whether they ask "Who is the audience?"
- A review by Passo argues the quality comes from the team and the resources given to it, not the markup. That limits what a library can copy. Structure and sentences transfer, headcount does not.

Every page in the mirror also opens with about 250 words of agent instructions. That shows Stripe expects agents as readers, and it is the first thing a human reader skips.

## 9. Style guide for Proseframe

Each rule has one sentence for the rule and a short note on where I saw it.

Page openings

1. Open every page with one sentence that starts with a verb and names the outcome, in under 25 words. Seen on Accept a payment and Upgrades.
2. Title task pages with a verb phrase and concept pages with a noun phrase. Seen across all pages.
3. Follow the promise with one short paragraph on what the feature does and what the steps produce. Seen on Webhooks.
4. Use sentence-case headings that name the task, such as "Create a handler" and "Test your handler". Seen on Webhooks.

Steps

5. Make each step a verb-phrase heading with one to three sentences before the code. Seen in the quickstart, at 25 to 60 words per step.
6. Say why when the reader could get a step wrong. Seen at "You must create the Checkout Session server-side because ...".
7. Mark optional steps "(Optional)" in the heading and place them after the working path. Seen in the quickstart and Webhooks.
8. End every task page with a step that shows what the reader should see. Seen at "Try it out".
9. End with three to five "See also" links and nothing after them. Seen on Webhooks and Payment Intents.

Samples

10. Introduce each sample with a sentence that says what it does and what to change. Seen at the webhook handler.
11. Write placeholders in one fake-looking style and say where the real value comes from. Seen as `<<YOUR_SECRET_KEY>>` and `whsec_...`.
12. Make a sample runnable on its own, and put the line that changed last. Seen on Payment Intents.
13. State setup once, at the start of the path, and never again. Seen in the quickstart's first step.
14. Put a warning directly above the sample that will trigger the mistake, under a heading that names it. Seen at "Don't manipulate the raw body request".

Limits and honesty

15. State limits as numbers with units, where the reader will hit them. Seen on Rate limits and in "up to 16 event destinations".
16. Write "can't" and "doesn't", then "Instead", then the alternative. Seen under "Unsupported event type behaviors".
17. Give a recommendation and its reason in adjacent sentences. Seen at "We generally discourage this practice because ...".
18. Use one fixed vocabulary for maturity, defined on one page, and label a feature on the page that documents it. Seen on Release phases.
19. Attach a version note to the sentence it changes, in a small labeled block. Seen under the lifecycle table.

Reference

20. Start an entry with one sentence on what it does and end it with one on what it returns. Seen on Create a PaymentIntent.
21. Write each parameter as name, type, required or optional, then one or two sentences, with the default in its own sentence. Seen at `confirm`.
22. Put cross-parameter constraints on the parameter that has them. Seen at `return_url`.
23. List each enum value on its own line, and mark the default with "(Default)". Seen at `capture_method`.

Length

24. Aim for about 1,000 prose words on the main path of a task page, and move anything else after it or to its own page. Seen in the quickstart; the 5,000-word webhooks page is the cautionary case.
25. Keep instructions for agents out of human pages. Seen in the mirror's repeated agent block.

## Sources

Stripe pages, read through their markdown form:

- https://docs.stripe.com/
- https://docs.stripe.com/get-started
- https://docs.stripe.com/payments/quickstart
- https://docs.stripe.com/payments/accept-a-payment
- https://docs.stripe.com/webhooks
- https://docs.stripe.com/payments/payment-intents
- https://docs.stripe.com/payments/paymentintents/lifecycle
- https://docs.stripe.com/api/payment_intents/create.md
- https://docs.stripe.com/upgrades
- https://docs.stripe.com/api/versioning
- https://docs.stripe.com/rate-limits
- https://docs.stripe.com/release-phases

Commentary:

- https://stripe.dev/blog/markdoc (redirected from https://stripe.com/blog/markdoc)
- https://markdoc.dev/docs/faq
- https://mintlify.com/blog/stripe-docs
- https://slab.com/blog/stripe-writing-culture
- https://www.knowledgeowl.com/blog/posts/code-examples-shine-like-stripe
- https://passo.uno/markdoc-review/

Search results only, not read in full: the Write the Docs Portland 2018 session page for "Making Your Code Examples Shine" (https://writethedocs-www.readthedocs.io/videos/portland/2018/making-your-code-examples-shine-larry-ullman/).
