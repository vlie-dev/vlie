//! xlint: static
//! verdict: javac 25.0.5 accept h=651cff88e75c0ab3 compiler.warn.static.not.qualified.by.type2(-,kindname.method)@8:15
class Registry {
    void run() {
        var helper = new Object() {
            static void reset() { }
        };
        helper.reset();
//~^ J07016 static-method-of-anonymous-class
    }
}
