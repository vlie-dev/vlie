//! tests: J08001 generic-record-component-from-the-matched-type
//! expect: none
//! verdict: javac 25.0.5 accept h=ffd4f408945eb9f3
record Box<T>(T value) {}

class U {
    int f(Box<String> b) {
        if (b instanceof Box(var v)) {
            return v.length();
        }
        return 0;
    }
}
