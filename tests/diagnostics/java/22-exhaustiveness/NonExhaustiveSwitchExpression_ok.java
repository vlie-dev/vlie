//! tests: J22001 all-enum-constants
//! tests: J22001 default-arm
//! tests: J22001 all-sealed-subtypes
//! tests: J22002 legacy-enum-statement
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1a51e2f16e062e0f
enum E { A, B }
sealed interface S permits A2, B2 {} final class A2 implements S {} final class B2 implements S {}
class T {
  int full(E e) { return switch (e) { case A -> 1; case B -> 2; }; }
  int deflt(E e) { return switch (e) { case A -> 1; default -> 0; }; }
  void stmt(E e) { switch (e) { case A -> {} } }
  int sealedFull(S s) { return switch (s) { case A2 a -> 1; case B2 b -> 2; }; }
}
