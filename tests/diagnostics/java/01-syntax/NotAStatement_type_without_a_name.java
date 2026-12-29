//! tests: J01073 type-without-a-name
//! verdict: javac 27.0.1.1 reject h=2d31e6b3c6355cf1 compiler.err.not.stmt@7:9 compiler.err.not.stmt@9:12 compiler.err.not.stmt@11:9 compiler.err.expected@11:12 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:15 compiler.err.not.stmt@15:9 compiler.err.expected@15:12 compiler.err.not.stmt@18:12 compiler.err.expected@18:14 compiler.err.not.stmt@21:15 compiler.err.not.stmt@23:15 compiler.err.expected@23:17 compiler.err.not.stmt@26:25 compiler.err.not.stmt@28:14
// A type with no name after it declares nothing: javac reads it as an
// expression, which is no statement.
class Types {
    void statements() {
        int ;
//      ^ J01073
        int[] ;
//      ^ J01073
        int , a = 1;
//      ^ J01073
//         ^ J01001
//            ^ J06004
        int = 5;
//      ^ J01073
//         ^ J01001
        int[] = null;
//      ^ J01073
//           ^ J01001
        String[] ;
//      ^ J01073
        String[] = null;
//      ^ J01073
//              ^ J01001
        java.lang.String[][] ;
//      ^ J01073
        for (int ; ; ) {}
//           ^ J01073
    }

    void literals() {
        int.class.getName();
        int[].class.getName();
        String[].class.getName();
        java.util.function.IntFunction<int[]> f = int[]::new;
    }
}
