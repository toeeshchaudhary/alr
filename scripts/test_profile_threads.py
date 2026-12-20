#!/usr/bin/env python3
"""Run the built-in profile-threads.py test suite under unittest discovery."""

import importlib.util
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))


def load_module():
    path = os.path.join(HERE, "profile-threads.py")
    spec = importlib.util.spec_from_file_location("profile_threads", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


if __name__ == "__main__":
    mod = load_module()
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(mod.ProfileThreadsTests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    sys.exit(0 if result.wasSuccessful() else 1)
