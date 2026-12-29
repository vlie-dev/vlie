//! tests: J08001 class-file-field-of-class-type-variable
//! verdict: javac 27.0.1.1 reject h=22007396b0699462 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:56 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:53
// A class file's field typed by its class's type variable takes the
// subclass's argument for it (JLS 8.2, 4.5.2): `JComboBox<E>`'s
// `protected ComboBoxModel<E> dataModel` is a `ComboBoxModel<String>` in a
// `JComboBox<String>`, read qualified or unqualified (AssertJ's
// `protected final ACTUAL actual`, read in spring's `HttpHeadersAssert`).
import javax.swing.JComboBox;

class Choices extends JComboBox<String> {
    void m() {
        Integer qualified = this.dataModel.getElementAt(0);
//                          ^ J08001 class-file-field-of-class-type-variable
        Integer unqualified = dataModel.getElementAt(0);
//                            ^ J08001 class-file-field-of-class-type-variable
    }
}
