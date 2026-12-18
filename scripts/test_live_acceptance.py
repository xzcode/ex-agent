"""Regression checks for the host's live acceptance code execution boundary."""
import ast
import unittest

from live_acceptance import ApprovalGate, FIXED_SOURCE


class SourceApprovalTests(unittest.TestCase):
    def test_coding_cookie_cannot_hide_executable_lines_in_a_comment(self):
        source = "# coding: unicode_escape\n#\\nraise RuntimeError('must never execute')\n" + FIXED_SOURCE
        # A Unicode-string AST incorrectly treats the hidden line as a comment.
        self.assertEqual(ast.dump(ast.parse(source)), ast.dump(ast.parse(FIXED_SOURCE)))
        # The host must inspect the same file bytes and decoding Python executes.
        self.assertFalse(ApprovalGate.safe_fixed_source(source))
        self.assertTrue(ApprovalGate.safe_fixed_source(FIXED_SOURCE))


if __name__ == "__main__":
    unittest.main()
