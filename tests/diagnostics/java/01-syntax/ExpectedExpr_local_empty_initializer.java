//! verdict: javac 27.0.1.1 reject h=2ca369044c0234e2 compiler.err.illegal.start.of.expr@3:22 compiler.err.illegal.start.of.expr@7:17 compiler.err.illegal.start.of.expr@9:24 compiler.err.illegal.start.of.expr@11:13 compiler.err.illegal.start.of.expr@13:14 compiler.err.illegal.start.of.expr@15:22 compiler.err.illegal.start.of.expr@17:32
class A {
    int f1 = 1, f2 = ;
                  // ^ J01008 empty-initializer

    void f() throws Exception {
        int x = ;
             // ^ J01008 empty-initializer
        int a = 1, b = ;
                    // ^ J01008 empty-initializer
        x = ;
         // ^ J01008 empty-initializer
        x += ;
          // ^ J01008 empty-initializer
        for (int i = ; i < 1; i++) {}
                  // ^ J01008 empty-initializer
        try (AutoCloseable r = ) {}
                            // ^ J01008 empty-initializer
    }
}
