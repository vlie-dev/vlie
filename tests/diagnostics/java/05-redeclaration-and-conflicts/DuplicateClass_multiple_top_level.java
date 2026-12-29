//! verdict: javac 27.0.1.1 reject h=3b5afbce991e8121 compiler.err.duplicate.class@9:1
// ===== file: First.java =====
package p;
class First {}
class Shared<T> { T value; }
// ===== file: Second.java =====
package p;
class Second {}
class Shared {}
//~^ J05001 two-files-one-module
