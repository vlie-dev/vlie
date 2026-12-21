//! tests: J05006 field-and-method-share-a-name
//! expect: none
//! verdict: javac 25.0.5 accept h=05854d982cae3bf7
class Fields {
    int size;

    int size() { return size; }

    static class Nested {
        int size;
    }
}
