#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""A docstring stays # with a hash in it."""

import os  # noqa: F401
import sys

VALUE = "a # in a string"
OTHER = f"{VALUE!r} # in an f-string"
NAMES = []  # type: list[str]
TEXT = '''
# inside a triple-quoted string
'''


def main():
    return len(sys.argv) + len(TEXT + OTHER + str(NAMES))


# SPDX-License-Identifier: MIT
if __name__ == "__main__":
    sys.exit(main())
