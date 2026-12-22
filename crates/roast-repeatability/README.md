# roast-repeatability

Within-profile repeatability.

    roest repeatability 2 3 4 --by first-crack --format json

compare groups explicit IDs by machine and profile ID. Both are required.
The snapshot_changed flag warns when embedded profile data differs.
Select comparable source units and coffee lots. This measures variation
within the selection without attributing it to a particular cause.

Choose start, first-crack or drop. A missing requested marker is an error.
Only finite bean readings at identical offsets across the whole group
contribute. The last duplicate wins. No interpolation. The summary reports
the root mean square of per-offset population standard deviations in
source units. Singletons and disjoint curves have no spread estimate.
JSON includes each roast's RMS deviation from the group mean, pointwise
ranges and phase statistics.
