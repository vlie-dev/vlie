//! verdict: javac 27.0.1.1 reject h=0839ee2889dfa06f compiler.err.expected@6:14 compiler.err.illegal.start.of.expr@8:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class A {
    void a() { int x =
    @Override
//           ^ J01001
    public int hashCode() { return 1; } //~ J01004 open-member-body-before-access-modifier
    public int foo(int value) { return value; }
}
