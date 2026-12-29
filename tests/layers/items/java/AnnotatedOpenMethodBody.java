//! verdict: javac 27.0.1.1 reject h=a25c8e4f85bf2735 compiler.err.annotation.type.not.applicable@6:5 compiler.err.mod.not.allowed.here@7:16 compiler.err.expected@7:24 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@7:36 compiler.err.illegal.start.of.expr@8:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class A {
    void a() { int x;
    @Override
    public int hashCode() { return 1; }
    public int foo(int pfoo) { return pfoo; }
    public long bar(long pbar) { return pbar; }
    public int baz(int pbaz) { return pbaz; }
}
