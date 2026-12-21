//! tests: J29001 empty-branch-with-else-or-block
//! expect: none
//! xlint: empty
//! verdict: javac 25.0.5 accept h=4d5e19590d0631ba
class Checks {
    void run(int x) {
        if (x > 0); else x++;
        if (x > 0) {}
    }
}
