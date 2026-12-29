//! tests: J09012 checkable-cast
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=cda0a7d075f31390
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

class Casts {
    void run(Object value, Collection<String> strings) {
        List<?> any = (List<?>) value;
        List<String> list = (List<String>) strings;
        String text = (String) value;
        Object up = (Object) new ArrayList<String>();
    }
}
