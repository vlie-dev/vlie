//! tests: J20001 qualified-constant-case-labels-before-an-empty-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2b5240a8e8896609
interface Ids {
    int START = 1;
    int END = 2;
}

class Tokens {
    static int kind(int id) {
        switch (id) {
        case Ids.START:
            return 1;
        case Ids.END:
            return 2;
        default:
        }
        return 0;
    }
}
