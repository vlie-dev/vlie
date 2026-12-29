//! verdict: javac 27.0.1.1 reject h=fdb6efca7dd199cc compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@4:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@19:21 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@25:22
class C {
    int f(boolean c) {
        int before = later;
                  // ^^^^^ J06004 local-outside-its-declaring-scope
        int later = 1;
        {
            int inner = 2;
            before += inner;
        }
        int v0 = before;
        int v1 = v0 + 1;
        int v2 = v1 + 1;
        int v3 = v2 + 1;
        int v4 = v3 + 1;
        int v5 = v4 + 1;
        int v6 = v5 + 1;
        int v7 = v6 + 1;
        int after = inner + v7;
                 // ^^^^^ J06004 local-outside-its-declaring-scope
        if (c) {
            int branch = 3;
            after += branch;
        } else {
            after += branch;
                  // ^^^^^^ J06004 local-outside-its-declaring-scope
        }
        return before + later + after;
    }
}
