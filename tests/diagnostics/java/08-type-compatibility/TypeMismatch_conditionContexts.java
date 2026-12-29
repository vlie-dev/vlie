//! verdict: javac 27.0.1.1 reject h=354f36ab6a96388c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:23 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:39 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:27
class A {
    void loop() { while (1) { } }
//                       ^ J08001 non-boolean-condition
    void cond() { if ("s") { } }
//                    ^^^ J08001 non-boolean-condition
    void ternaryCondition() { int z = 1 ? 2 : 3; }
//                                    ^ J08001 non-boolean-condition
    void idx(int[] a) { a["0"] = 1; }
//                        ^^^ J08001 non-integral-array-index
}
