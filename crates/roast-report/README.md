# roast-report

Printable roast laboratory reports.

    roest report 2 3 --channels bt,et,ror --out comparison.html

render produces a standalone HTML report with embedded SVG, recorded
identities, phase timings, weight changes and a timing comparison against
the first record. Use plot aliases or raw:KEY. Select compatible scales.
An unavailable channel across the entire selection is an error. Missing
fields display as a dash. No scripts, tracking or remote resources.
The CLI creates a new owner-only file. Treat it as private.
