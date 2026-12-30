//! tests: J06005 inner-class-method-named-like-a-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=62958cef2832a408
// A simple name in an expression names a variable (JLS 6.5.6.1), so a method
// of an anonymous or local class named like a field or a parameter outside
// it never hides that variable: `delegate.entrySet()` reads the field and
// `answer.answer(..)` the parameter.
import java.util.AbstractSet;
import java.util.Iterator;
import java.util.Map;
import java.util.Set;

class Outer {
    interface Answer {
        Object answer(Object o);
    }

    private final Map<String, String> delegate = null;

    Set<Map.Entry<String, String>> entries() {
        return new AbstractSet<Map.Entry<String, String>>() {
            Set<Map.Entry<String, String>> delegate() {
                return delegate.entrySet();
            }

            public Iterator<Map.Entry<String, String>> iterator() {
                return delegate().iterator();
            }

            public int size() {
                return delegate.size();
            }
        };
    }

    Answer wrap(final Answer answer) {
        return new Answer() {
            public Object answer(Object o) {
                return answer.answer(o);
            }
        };
    }

    void local(final Answer answer) {
        class Wrapper {
            Object answer(Object o) {
                return answer.answer(o);
            }
        }
    }
}
