//! tests: J01104 qualified-call
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8df298e856edbc55
// A method named `yield` is called through a qualifier.
class Steps {
    void yield(int a, int b) {}

    static void yield() {}

    void run() {
        this.yield(1, 2);
        Steps.yield();
    }
}
