//! tests: J07016 instance-method-of-anonymous-class
//! xlint: static
//! expect: none
//! verdict: javac 27.0.1.1 accept h=11bd9dc9df2f546f
class Registry {
    void run() {
        var helper = new Object() {
            void reset() { }
        };
        helper.reset();
    }
}
