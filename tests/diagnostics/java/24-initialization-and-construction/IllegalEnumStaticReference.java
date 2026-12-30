//! verdict: javac 27.0.1.1 reject h=5bef3520bb7e8bed compiler.err.illegal.enum.static.ref@3:27 compiler.err.illegal.enum.static.ref@11:9 compiler.err.illegal.enum.static.ref@13:28 compiler.err.illegal.enum.static.ref@17:16 compiler.err.illegal.enum.static.ref@19:44
enum Level {
    LOW() { Object next = HIGH; },
//~^ J24013 constant-body-reads-a-constant
    HIGH;

    static int count;
    static final Object NONE = null;

    Level() {
        count++;
//~^ J24013 constructor-reads-a-static-field
        Object none = Level.NONE;
//~^ J24013 constructor-reads-a-non-constant-final-field
    }

    int seen = count;
//~^ J24013 instance-field-initializer-reads-a-static-field
    { Runnable task = () -> { Object low = LOW; }; }
//~^ J24013 lambda-in-an-instance-initializer
}
