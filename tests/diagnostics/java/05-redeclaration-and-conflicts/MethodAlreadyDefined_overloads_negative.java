//! tests: J05007 overloads-differ-in-parameter-types
//! expect: none
//! verdict: javac 25.0.5 accept h=b9e486837b877978
class Methods {
    void run(int n) {}

    void run(long n) {}

    void run(int n, int m) {}

    <T> void run(T value) {}
}
