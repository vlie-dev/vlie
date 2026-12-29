//! expect: none
//! verdict: javac 27.0.1.1 accept h=bbd2e339db05bf8c
class Arithmetic {
    int add(int x, int y) {
        return x + y;
    }

    boolean compare(int x, int y) {
        return x > y;
    }

    void assign(int x) {
        int a = x;
        int b = a + 1;
    }
}
