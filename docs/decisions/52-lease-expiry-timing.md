# Issue 52 decision record

Status is proposed - waits for the maintainer.

- **Chosen**: use the time immediately before the take request as the start
  time for each expiry check. The work lease and the review lock each have
  their own start time.
- **Why**: a slow request can delay the test setup. A common start time
  after setup subtracts this delay from the measured lease duration, and the
  test then fails although the broker is correct.
- **Dropped**: larger time limits or margins. A larger margin would let
  more early expiry events pass the test.
