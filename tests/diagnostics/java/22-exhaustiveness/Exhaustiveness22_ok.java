//! tests: J22002 all-sealed-subtypes
//! tests: J22002 default-arm
//! tests: J22003 subtype-pattern-first
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fe78f6f5e41027c8
sealed interface S permits A, B {} final class A implements S {} final class B implements S {}
interface Animal {} interface Dog extends Animal {}
class T {
  void fullStmt(S s) { switch (s) { case A a -> {} case B b -> {} } }
  void deflt(S s) { switch (s) { case A a -> {} default -> {} } }
  void wellOrdered(Animal a) { switch (a) { case Dog d -> {} case Animal x -> {} } }
}
