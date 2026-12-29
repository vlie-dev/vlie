//! tests: J08001 class-file-field-of-class-type-variable-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=05405305fc22f94f
// The inherited class-file field has the subclass's argument, so its
// elements are `String`s with `String`'s members.
import javax.swing.JComboBox;

class Choices extends JComboBox<String> {
    int m() {
        String qualified = this.dataModel.getElementAt(0);
        String unqualified = dataModel.getElementAt(0);
        return dataModel.getElementAt(0).length();
    }
}
