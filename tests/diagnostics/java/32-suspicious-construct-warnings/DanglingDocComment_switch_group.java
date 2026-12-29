//! tests: J32005 local-type-declaration-in-case-group
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=76affe57ab033b8d compiler.warn.dangling.doc.comment@10:13 compiler.warn.dangling.doc.comment@13:17 compiler.warn.dangling.doc.comment@25:22 compiler.warn.dangling.doc.comment@39:17
// No statement or brace precedes the first statement of a `case L:` group,
// so a local type there also saves the comments from before it, and a local
// variable saves the ones after its name as in a block.
class Groups {
    void m(int k) {
        switch (k) {
            /** before the first label */
//          ^ J32005 local-type-declaration-in-case-group
            case 1:
                /** first of the first group */
//              ^ J32005 local-type-declaration-in-case-group
                /** documents A */
                class A {}
                /** later in the group */
                /** documents B */
                class B {}
                break;
            case 2:
                /** before a variable */
                /** documents x */
                int x = 0;
                int y/** after a name */;
//                   ^ J32005 local-type-declaration-in-case-group
                break;
            /** before a label after statements */
            case 3:
                k++;
            case 4:
            /** between labels */
            case 5:
                /** documents R */
                record R() {}
        }
        int z = switch (k) {
            case 1:
                /** in a switch expression */
//              ^ J32005 local-type-declaration-in-case-group
                /** documents E */
                enum E { X }
                yield 1;
            default:
                yield 2;
        };
    }
}
