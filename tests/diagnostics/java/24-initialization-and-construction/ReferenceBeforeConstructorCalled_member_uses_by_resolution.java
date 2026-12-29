//! tests: J24002 qualified-this-of-class-under-construction
//! tests: J24002 inner-class-creation
//! tests: J24002 field-in-invocation-arguments
//! tests: J24002 inherited-instance-method
//! verdict: javac 27.0.1.1 reject h=2c88fab6907a0b56 compiler.err.cant.ref.before.ctor.called@20:28 compiler.err.cant.ref.before.ctor.called@26:9 compiler.err.cant.ref.before.ctor.called@32:15 compiler.err.cant.ref.before.ctor.called@37:17 compiler.err.cant.ref.before.ctor.called@43:14
class Base {
    Base(Object seed) {}

    int helper() {
        return 1;
    }
}

class Built extends Base {
    int count;

    class Inner {}

    Built() {
        Object self = Built.this;
//~^ J24002 qualified-this-of-class-under-construction
        super(null);
    }

    Built(int a) {
        new Inner();
//      ^^^ J24002 inner-class-creation
        super(null);
    }

    Built(long a) {
        super(count);
//            ^^^^^ J24002 field-in-invocation-arguments
    }

    Built(short a) {
        int h = helper();
//              ^^^^^^ J24002 inherited-instance-method
        super(null);
    }

    Built(byte a) {
        this(count + 1);
//           ^^^^^ J24002 field-in-invocation-arguments
    }
}
