//! tests: J09010 beside-suppression-annotation
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=b7ab6dc273ab8ecf compiler.warn.raw.class.use@17:35 compiler.warn.raw.class.use@22:9
import java.util.List;

// The members of a class are not in scope in its modifiers.
@SuppressWarnings("rawtypes")
class Header {
    List covered;

    @interface SuppressWarnings {
        String[] value();
    }
}

class Body {
    @SuppressWarnings("rawtypes") List other;
//                                ^^^^ J09010 beside-suppression-annotation

    @SuppressWarnings("rawtypes")
    static class Nested {
        List member;
//      ^^^^ J09010 beside-suppression-annotation
    }

    @interface SuppressWarnings {
        String[] value();
    }
}
