//! tests: J05006 field-and-method-share-a-name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=05854d982cae3bf7
class Fields {
    int size;

    int size() { return size; }

    static class Nested {
        int size;
    }
}
