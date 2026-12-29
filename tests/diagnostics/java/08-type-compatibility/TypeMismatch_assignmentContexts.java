//! verdict: javac 27.0.1.1 reject h=9d4f8c023eae135c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:32 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:27 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.conditional,-)@13:47
class A {
    int f = "x";
//          ^^^ J08001 field-initializer
    int r() { return "x"; }
//                   ^^^ J08001 return-value
    void assign() { int x; x = "y"; }
//                             ^^^ J08001 assignment
    int[] arr = { 1, "b" };
//                   ^^^ J08001 array-initializer-element
    <S> S make() { return "x"; }
//                        ^^^ J08001 return-to-rigid-type-variable
    void ternary(boolean c) { int y = c ? 1 : "a"; }
//                                            ^^^ J08001 conditional-operand
}
