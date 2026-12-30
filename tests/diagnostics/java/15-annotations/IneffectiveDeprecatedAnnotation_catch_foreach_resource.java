//! tests: J15017 deprecated-on-catch-foreach-resource
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=08d523ea89287d89 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@8:51 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@12:40 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@16:75 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@18:40
import java.util.List;

class Holder {
    void run(List<String> items, Object o) throws Exception {
        for (final @Deprecated /*2*/ String /*3*/ item : items) {}
        //~^ J15017 deprecated-on-catch-foreach-resource
        try {
            throw new Exception();
        } catch (@Deprecated Exception e) {}
        //~^ J15017 deprecated-on-catch-foreach-resource
        try {
            throw new Exception();
        } catch (final @Deprecated RuntimeException | java.io.IOException e) {}
        //~^ J15017 deprecated-on-catch-foreach-resource
        try (@Deprecated AutoCloseable r = null) {}
        //~^ J15017 deprecated-on-catch-foreach-resource
        // A pattern variable is no declaration javac checks.
        if (o instanceof @Deprecated String s) {}
        if (o instanceof final @Deprecated CharSequence c) {}
    }
}
