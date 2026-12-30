//! tests: J13016 superclass-native-or-unnamed-class
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=1b020a412457d63e compiler.warn.override.equals.but.not.hashcode@9:1 compiler.warn.override.equals.but.not.hashcode@16:1 compiler.warn.override.equals.but.not.hashcode@23:1 compiler.warn.override.equals.but.not.hashcode@29:29 compiler.warn.override.equals.but.not.hashcode@37:9
// `equals(Object)` overridden while the `hashCode()` the class has is still
// `Object`'s: under a source and a class-file superclass, as a `native`
// method, in an anonymous class and in a local class.
class Base {}

class UnderSource extends Base {
//~^ J13016 superclass-native-or-unnamed-class
    public boolean equals(Object o) {
        return true;
    }
}

class UnderClassFile extends Thread {
//~^ J13016 superclass-native-or-unnamed-class
    public boolean equals(Object o) {
        return true;
    }
}

class Native {
//~^ J13016 superclass-native-or-unnamed-class
    public native boolean equals(Object o);
}

class Unnamed {
    Object o = new Object() {
    //~^ J13016 superclass-native-or-unnamed-class
        public boolean equals(Object a) {
            return true;
        }
    };

    void m() {
        class Local {
        //~^ J13016 superclass-native-or-unnamed-class
            public boolean equals(Object a) {
                return true;
            }
        }
    }
}
