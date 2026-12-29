//! tests: J07007 static-member-through-its-type
//! expect: none
//! xlint: static
//! verdict: javac 27.0.1.1 accept h=4aa9f5f309e8f3c5
class Counter {
    static int total;
    int own;

    static void reset() {}

    void run(Counter other) {
        Counter.total = 1;
        Counter.reset();
        reset();
        total++;
        other.own = 2;
    }
}
