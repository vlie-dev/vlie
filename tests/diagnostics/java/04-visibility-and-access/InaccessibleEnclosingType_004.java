//! tests: J04004 annotation-interface-member-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=302127b95c41b811
// ===== file: Ann.java =====
package a;
public @interface Ann {
    class Binder { public static int install() { return 1; } }
    interface Helper { static int h() { return 5; } }
    int CONST = 7;
}
// ===== file: User.java =====
package b;
import a.Ann;
class User {
    int nestedClass() { return Ann.Binder.install(); }
    int nestedIface() { return Ann.Helper.h(); }
    int constant() { return Ann.CONST; }
}
