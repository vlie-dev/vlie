//! tests: J24001 forward-reference
//! verdict: javac 27.0.1.1 reject h=cfdd786dccfa885c compiler.err.illegal.forward.ref@5:19 compiler.err.illegal.forward.ref@7:58
@interface Ann { int value(); }
class C {
    static { @Ann(K) int local = 0; }
//                ^ J24001 forward-reference
    static java.util.function.IntUnaryOperator r = (@Ann(K) int x) -> x;
//                                                       ^ J24001 forward-reference
    static final int K = 2;
}
