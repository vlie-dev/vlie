//! tests: J07001 anonymous-class-in-a-static-method-reads-its-inherited-members
//! expect: none
//! verdict: javac 27.0.1.1 accept h=92f694c9969521c8
import java.util.function.Function;

abstract class Cursor {
    final CharSequence text;

    Cursor(CharSequence text) { this.text = text; }

    abstract int next(int start);

    int endOfData() { return -1; }
}

class Split {
    static Function<CharSequence, Cursor> on() {
        return text -> new Cursor(text) {
            @Override
            int next(int start) {
                return text.length() > start ? start : endOfData();
            }
        };
    }

    static Cursor direct(CharSequence s) {
        return new Cursor(s) {
            @Override
            int next(int start) {
                return text.length() + endOfData();
            }
        };
    }

    static Cursor local(CharSequence s) {
        class Local extends Cursor {
            Local() { super(s); }

            @Override
            int next(int start) {
                return text.length() + endOfData();
            }
        }
        return new Local();
    }
}
