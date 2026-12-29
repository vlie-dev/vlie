//! tests: J54002 off-by-default
//! expect: none
//! release: 11
//! verdict: javac 27.0.1.1 accept h=7e53b2086b33cb17
class TemporaryObjectOnToString {
    String text(int i) {
        return Integer.valueOf(i).toString();
    }

    int compare(int a, int b) {
        return Integer.valueOf(a).compareTo(b);
    }
}
