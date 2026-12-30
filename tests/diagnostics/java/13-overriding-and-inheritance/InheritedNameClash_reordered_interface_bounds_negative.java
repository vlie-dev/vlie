//! expect: none
//! verdict: javac 27.0.1.1 accept h=2dfdc32ce659c1ec
interface I { <T extends Cloneable & Iterable> void f(); } abstract class A implements I { public abstract <T extends Iterable & Cloneable> void f(); }
