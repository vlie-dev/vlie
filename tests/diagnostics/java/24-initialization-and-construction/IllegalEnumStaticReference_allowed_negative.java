//! tests: J24013 constants-and-later-code
//! expect: none
//! verdict: javac 25.0.5 accept h=ee28e527d254b4b6
enum Level {
    LOW, HIGH { void show() { Object low = LOW; } };

    static final int LIMIT = 3;
    static final String NAME = "level";
    static int count;

    Level() {
        int limit = LIMIT;
        String name = NAME;
        int count = 0;
        count++;
    }

    void show() { count++; Object high = HIGH; }
    static { Object low = LOW; }
    class Part { Object low = LOW; }
    Object anonymous = new Object() { Object high = HIGH; };
}
