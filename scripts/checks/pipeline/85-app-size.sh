#!/bin/bash
# The program and the signed bundle are within 12 MB, without the language files; the bundle carries the licence
# and the credits, and the program no path of this home folder. Prove: 13 MB are added to the program and to a
# copy of the bundle, the credits are taken out of the copy and a home path is added; all four must be caught.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" size
