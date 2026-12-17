# Security

Rung opens files from people you may not trust, so a file that makes it
crash, hang, use unbounded memory, write somewhere it should not, or put
live escape sequences or script into its output is a security problem and we
want to hear about it.

## Reporting

Please report privately, not in a public issue.

Contact: security@tractian.com

Include the Rung version (`rung doctor`), your operating system, the command
you ran and, if you can share it, the file. If the file is confidential, say
so and describe it instead; do not send a real plant program you are not free
to share.

## What to expect

No response times are promised yet.

## What Rung does to stay safe

The list of rules, with the test that holds each one, is in
`docs/ARCHITECTURE.md` under "Security". In short: no network, no writing
while reading, XML with a DOCTYPE refused, sizes and decompression capped,
names from files never used as paths, output sanitised, protected content
never decoded.

## Out of scope

- A file that is read with a wrong result but safely. That is a bug; open an
  ordinary issue.
- Problems that need a changed Rung binary or a changed build.
