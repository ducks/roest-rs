# roast-fingerprints

Roast curve fingerprints.

    roest similar 2 3 4 --bins 32 --format json

rank compares the first selected roast to each remaining ID. Smaller
distances mean closer bean-temperature shapes. Duration differences are
reported separately. This comparison cannot establish flavor similarity.

fingerprint computes equally spaced time bins from elapsed zero through
drop (or end when drop is absent). Each bin uses the arithmetic mean of
finite recorded readings, keeping the last duplicate. No interpolation.
Every bin must contain data. Use 4 to 1024 bins. The vector is centered and
scaled by its population standard deviation. Distance is the RMS difference
of these dimensionless vectors. Positive affine temperature conversions
preserve shape. Flat curves and incomplete coverage return errors.
