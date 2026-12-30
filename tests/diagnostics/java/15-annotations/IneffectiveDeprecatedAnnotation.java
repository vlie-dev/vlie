//! tests: J15017 deprecated-on-local-or-parameter
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=f826a89849464160 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@5:30 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@7:25 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@9:30
class Holder {
    void run(@Deprecated int p) {
        //~^ J15017 deprecated-on-local-or-parameter
        @Deprecated int local = p;
        //~^ J15017 deprecated-on-local-or-parameter
        for (@Deprecated int i = 0; i < local; i++) {
            //~^ J15017 deprecated-on-local-or-parameter
        }
    }
}
