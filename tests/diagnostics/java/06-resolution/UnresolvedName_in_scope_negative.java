//! tests: J06004 name-in-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=178eaa3896a19a08
class B { int inherited; }
class C extends B {
    int field;
    int f(int p) {
        int local = 1;
        return field + p + local + inherited;
    }
}
