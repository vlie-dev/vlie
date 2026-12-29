//! tests: J27018 qualified-yield-call
//! expect: none
//! release: 13
//! verdict: javac 27.0.1.1 accept h=90d8f8ed3de3ddf2
class Steps {
    void yield(int step) {}

    void run() {
        this.yield(1);
        Steps.this.yield(2);
    }
}
