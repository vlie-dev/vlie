//! tests: J29002 cast-changes-the-type
//! expect: none
//! xlint: cast
//! verdict: javac 25.0.5 accept h=71bde860c744e72e
class Casts {
    void run(String text, Object value) {
        Object up = (Object) text;
        CharSequence chars = (CharSequence) text;
        long wide = (long) 3;
        String down = (String) value;
        Runnable task = (Runnable) () -> {};
    }
}
