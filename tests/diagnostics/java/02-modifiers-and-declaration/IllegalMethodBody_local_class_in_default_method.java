//! verdict: javac 27.0.1.1 reject h=e9f03471c32b1fe2 compiler.err.missing.meth.body.or.decl.abstract@5:18
interface LocalClassInDefaultMethod {
    default void f() {
        class Local {
            void g();
//                  ^ J02016 concrete-method-without-body
        }
    }
}
