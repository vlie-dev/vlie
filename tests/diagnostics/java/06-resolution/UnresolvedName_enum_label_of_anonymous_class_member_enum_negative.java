//! tests: J06004 enum-label-of-anonymous-class-member-enum
//! expect: none
//! from: jetty RFC9110QuotedStringTokenizer
//! verdict: javac 27.0.1.1 accept h=bc968e892017e9f4
import java.util.Iterator;

class Tokenizer {
    Iterator<String> tokenize(String string) {
        return new Iterator<>() {
            private enum State {
                START,
                END,
            }

            State state = State.START;

            @Override
            public boolean hasNext() {
                switch (state) {
                    case START -> {
                        state = State.END;
                        return true;
                    }
                    case END -> {
                        return false;
                    }
                }
                return false;
            }

            @Override
            public String next() {
                return string;
            }
        };
    }
}
