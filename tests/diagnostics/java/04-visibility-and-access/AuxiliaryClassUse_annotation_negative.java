//! tests: J04007 annotation-in-its-own-file-or-own-file-named
//! expect: none
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=2c22340f753d4915
// ===== file: p/Named.java =====
package p;
public @interface Named {}
// ===== file: p/U.java =====
package p;
@Named
@Local
class U {
    @Local
    void m(@Named int a) {}
}
@interface Local {}
