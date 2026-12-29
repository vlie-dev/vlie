//! verdict: javac 27.0.1.1 reject h=2fb101fd514cdbb9 compiler.err.variable.not.allowed@9:13 compiler.err.class.not.allowed@13:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@14:19
// The error stands at the name declared, or at a type declaration's keyword.
class Bodies {
    void f(boolean flag) {
        if (flag)
            @Deprecated
//          ^ J01077 declaration-over-several-lines
            int
            count = 1;
        while (flag)
            @Deprecated
//          ^ J01075
            class Local {}
        if (flag) String = 3;
//                ^ J08006
    }
}
