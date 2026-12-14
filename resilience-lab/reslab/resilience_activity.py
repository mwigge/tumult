"""The step of the resilience lessons that Tumult runs with Python.

The experiments of the resilience lab name this program as `${helper}`; the
lab fills in its path for each run. It needs the standard library alone.
The other steps come from the step programs of the DR lab (`${dr_helper}`:
stop a server of the pair, wait for the orders app) and of the performance
lab (`${shop_helper}`: hold while the load runs).

    checkout URL
        Ask for one checkout at URL, the checkout of the shop, and print
        the HTTP status of the answer: 200 when it worked, 503 when the
        shop or what it calls failed, 0 when nothing answers.
"""

import sys
import urllib.request
from urllib.error import HTTPError

TIMEOUT_S = 3
# Calls to the shop of the lab go straight to it, never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
USAGE = "usage: resilience_activity.py checkout URL"


def checkout(url: str) -> int:
    """The HTTP status of one checkout at `url`; 0 when it does not answer."""
    try:
        # The address is the shop of the lab, from the experiment.
        with OPENER.open(url, timeout=TIMEOUT_S) as answer:  # nosec B310
            answer.read()
            return int(answer.status)
    except HTTPError as error:
        return error.code
    except OSError:
        return 0


def main(argv: list[str]) -> int:
    match argv:
        case ["checkout", url]:
            print(checkout(url))
            return 0
    print(USAGE, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
