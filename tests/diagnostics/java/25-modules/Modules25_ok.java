//! expect: none
//! verdict: javac 27.0.1.1 accept h=41fc422c2a6a6187
// ===== file: com.app/p/S1.java =====
package p; public interface S1 {}
// ===== file: com.app/p/S2.java =====
package p; public interface S2 {}
// ===== file: com.app/p/P.java =====
package p; public interface P {}
// ===== file: com.app/p/A.java =====
package p; public class A implements P { public A() {} }
// ===== file: com.app/q/Q.java =====
package q; public interface Q {}
// ===== file: com.app/q/B.java =====
package q; public class B implements Q { public B() {} }
// ===== file: com.app/r/R.java =====
package r; public class R {}
// ===== file: com.app/module-info.java =====
module com.app { requires java.base; requires java.sql; exports p; exports q; opens r; uses p.S1; uses p.S2; provides p.P with p.A; provides q.Q with q.B; }
