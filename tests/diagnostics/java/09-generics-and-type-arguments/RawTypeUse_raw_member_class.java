//! tests: J09010 member-class-of-raw-type
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=86f1a27bb893af9a compiler.warn.raw.class.use@19:23 compiler.warn.raw.class.use@19:37 compiler.warn.raw.class.use@19:47 compiler.warn.raw.class.use@19:63 compiler.warn.raw.class.use@28:19 compiler.warn.raw.class.use@30:5 compiler.warn.raw.class.use@32:8 compiler.warn.raw.class.use@39:5 compiler.warn.raw.class.use@41:8
package raw;

import raw.Out.Mid;

class Out<T> {
    class Mid {
        class In {}
    }

    static class Nest<U> {
        class Leaf {}
    }

    // Condition: a qualifier written without arguments names the generic
    // enclosing class raw, so each member class below it is raw too.
    void m(raw.Out.Mid.In a, Out.Mid.In b, Out.Mid c, Out.Nest.Leaf d) {}
//                    ^ J09010 member-class-of-raw-type
//                                  ^ J09010 member-class-of-raw-type
//                                            ^ J09010 member-class-of-raw-type
//                                                            ^ J09010 member-class-of-raw-type
}

// Condition: a member class named in a class that extends its enclosing
// class raw is inherited from a raw type.
class Sub extends Out {
//                ^^^ J09010 member-class-of-raw-type
    Mid simple;
//  ^^^ J09010 member-class-of-raw-type
    Mid.In qualified;
//     ^ J09010 member-class-of-raw-type
}

// Condition: a member class imported by its name has no enclosing type to
// take arguments from.
class Imported {
    Mid simple;
//  ^^^ J09010 member-class-of-raw-type
    Mid.In qualified;
//     ^ J09010 member-class-of-raw-type
}
