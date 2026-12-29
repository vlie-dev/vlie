//! verdict: javac 27.0.1.1 reject h=629805457c909b47 compiler.err.cant.assign.val.to.this@4:9 compiler.err.cant.assign.val.to.this@6:15 compiler.err.cant.assign.val.to.this@8:10
class Holder {
    void reset() {
        this = null;
//~^ J07009 this-assigned
        Holder.this = null;
//~^ J07009 qualified-this-assigned
        (this) = null;
//~^ J07009 parenthesized-this-assigned
    }
}
