//! tests: J28019 declaration-without-comment
//! expect: none
//! options: -Xdoclint -nowarn
//! verdict: javac 27.0.1.1 accept h=08bfbad1739d343e
// doclint reports a missing comment as an ordinary warning, which
// `-nowarn` drops.
public class DocMissingComment_nowarn_negative {
    public int a;
}
