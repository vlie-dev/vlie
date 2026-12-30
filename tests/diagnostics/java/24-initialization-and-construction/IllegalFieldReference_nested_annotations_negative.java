//! tests: J24001 nested-declaration-annotations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=61fecd73e854ecae
@interface Ann { int value(); }
class C {
    static { @Ann(K) class L {} }
    static Runnable r = () -> { @Ann(K) class L {} };
    static Object o = new Object() { @Ann(K) class L {} };
    static final int K = 2;
}
