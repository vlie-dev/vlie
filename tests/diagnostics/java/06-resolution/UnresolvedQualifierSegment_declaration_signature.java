//! tests: J06001 declaration-names-type-of-missing-package
//! verdict: javac 27.0.1.1 reject h=2f3b9c4ddba501f9 compiler.err.doesnt.exist@6:13 compiler.err.doesnt.exist@9:9 compiler.err.doesnt.exist@9:26 compiler.err.doesnt.exist@15:17
import java.util.List;

class Holder {
    nope.pkg.Widget widget;
    //~^ J06001 declaration-names-type-of-missing-package

    nope.Gadget make(gone.Part part) {
    //~^ J06001 declaration-names-type-of-missing-package
    //~^^ J06001 declaration-names-type-of-missing-package
        return null;
    }

    List<missing.Item> items;
    //~^ J06001 declaration-names-type-of-missing-package
}
