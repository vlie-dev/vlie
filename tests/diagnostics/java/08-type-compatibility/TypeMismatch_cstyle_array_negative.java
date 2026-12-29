//! tests: J08001 c-style-array-declarators
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6ee5c7f5242e463e
class T {
    void f() {
        int a[] = {1, 2}, b = 3, c[][] = {{4}};
        String s[] = {"x"}, t = "y";
    }
}
