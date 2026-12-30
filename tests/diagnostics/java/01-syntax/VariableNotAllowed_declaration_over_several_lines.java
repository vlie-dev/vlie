//! tests: J01077 declaration-over-several-lines
//! verdict: javac 27.0.1.1 reject h=cbc1ba5a6f5fd76c compiler.err.variable.not.allowed@10:13 compiler.err.class.not.allowed@14:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@15:19
// The error stands at the name declared, or at a type declaration's keyword.
class Bodies {
    void f(boolean flag) {
        if (flag)
            @Deprecated
//          ^ J01077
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
