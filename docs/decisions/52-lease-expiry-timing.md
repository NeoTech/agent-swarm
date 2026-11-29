# Measure each lease from its take request

Use the time immediately before the take request as the start time for
each expiry check. A slow request can delay the test setup. A common start time
after setup subtracts this delay from the measured lease duration.

Keep the existing time limits and margins. A larger margin would let
more early expiry events pass the test.
