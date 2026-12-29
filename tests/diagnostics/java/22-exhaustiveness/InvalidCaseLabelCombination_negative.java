//! tests: J22011 null-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=62ca0bfb9436e6c4
class T {
    void a(Integer i) {
        switch (i) {
            case 1, 2: break;
            case null, default: break;
        }
    }
}
