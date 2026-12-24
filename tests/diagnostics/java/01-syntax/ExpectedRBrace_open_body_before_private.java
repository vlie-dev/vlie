//! verdict: javac 25.0.5 reject h=939890fb4be5ea66 compiler.err.illegal.start.of.expr@6:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class A {
    void a() { int x;
    private void b() {} //~ J01004 open-member-body-before-access-modifier
}
