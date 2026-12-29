//! tests: J21001 field-named-before-switch-block-local
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7d26e9b541357183
// A local a switch block declares is in scope from its declaration to the
// end of the block (JLS 6.3), so the same name in an earlier statement, of
// its own group or of an earlier one, names the field it shadows.
class TokenManager {
    StringBuilder image = new StringBuilder();

    void lexicalActions(int kind) {
        switch (kind) {
            case 1:
                image.append('a');
                break;
            case 2:
                image.append('b');
                String image = "local";
                image.length();
                break;
            case 3:
                image = "later";
                image.length();
                break;
            default:
                break;
        }
    }
}
