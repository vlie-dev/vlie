//! verdict: javac 27.0.1.1 reject h=4c67a0c0a4fddfdd compiler.err.illegal.start.of.expr@6:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class A {
    void a() { int x;
    public void b() {} //~ J01004 open-member-body-before-access-modifier
}
