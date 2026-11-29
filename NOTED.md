# TODO

- [ ] Replace hard-coded policy values with named configuration constants in Julim. Start with SQL interval literals and repeated duration defaults such as 30-day retention, 30-minute expiry, and 10-second delays. Define each policy in its owning Rust module or shared configuration, bind it in queries, and preserve the current defaults and boundary behavior. Review database enforcement and browser timers for duplicated values as each policy moves.
