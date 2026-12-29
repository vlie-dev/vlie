//! tests: J05005 same-name-in-sibling-scopes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=225df33d7f5dd7f6
class Scopes {
    int count;

    void locals(boolean flag) {
        if (flag) {
            int value = 1;
        } else {
            int value = 2;
        }
        for (int i = 0; i < 1; i++) {}
        for (int i = 0; i < 1; i++) {}
        int count = 3;
        Runnable r = () -> {
            int inner = count;
        };
    }
}
