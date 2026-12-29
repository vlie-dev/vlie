//! tests: J08001 in-anonymous-class-field-initializer
//! tests: J08001 in-anonymous-class-initializer-block
//! tests: J08001 in-local-class-field-initializer
//! tests: J08001 in-class-nested-in-an-anonymous-class-method
//! verdict: javac 27.0.1.1 reject h=c80c695727eef6a1 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:33
class Inventory {
    void open() {
        Object counter = new Object() {
            int total = "none";
//~^ J08001 in-anonymous-class-field-initializer
            {
                int count = "zero";
//~^ J08001 in-anonymous-class-initializer-block
            }
        };
        class Shelf {
            long width = "wide";
//~^ J08001 in-local-class-field-initializer
        }
        Object outer = new Object() {
            void fill() {
                Object inner = new Object() {
                    int depth = "deep";
//~^ J08001 in-class-nested-in-an-anonymous-class-method
                };
            }
        };
    }
}
