//! verdict: javac 27.0.1.1 reject h=1cfc7d4193502bf4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:46 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:34
class Outer<T> {
    class Inner {
        T value;
    }
}

class Use {
    void make(Outer<String> outer) {
        Object a = outer.new Inner() {
            void run() {
                Outer<String>.Inner self = this;
                Outer.Inner raw = this;
                Outer<Integer>.Inner other = this;
//                                           ^ J08001 qualified-anonymous-class-supertype
                String text = value;
                Integer number = value;
//                               ^ J08001 qualified-anonymous-class-supertype
            }
        };
    }
}
