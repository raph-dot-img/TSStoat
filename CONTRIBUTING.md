# Contribute

Read `SPEC.md` first: it is the authority. Then read `docs/ARCHITECTURE.md`. The invariants of `SPEC.md`, section 4, have no exception.

1. Prepare your machine with `docs/BUILDING.md`.
2. For a large change, open an issue first.
3. Make one commit for each logical change. Code, comments and commits are in English.
4. Run `cargo xtask verify`. It must end with `TSSTOAT VERIFY: PASS`.
5. Open a pull request. Say what changes for the user, and which invariant it touches.

## Rules

- A test uses `tss-mock`, never a real instance. Do not create an account for a test.
- No key, token or password in the repository, even in a test. Throwaway keys are made during the test, or only their public part is stored.
- A test for an invariant has its number in its name, and `docs/INVARIANTS.md` names it.
- A security correction comes with a test that fails without it.
- A released migration, a fixture and a frozen vector never change. Add a new one.
- A new dependency needs a reason. `cargo deny` checks its licence and its source. OpenSSL is refused.
- A choice that the code cannot explain goes into `docs/adr/`.
- Never weaken an invariant to make a function work. Disable the function, and write why in `docs/BLOCKERS.md`.

A security problem follows `SECURITY.md`, not an issue. Contributions are under the licence of the project, AGPL-3.0-only.
