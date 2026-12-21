//! options: --limit-modules java.sql
//! tests: J25045 module-within-limit-modules
//! expect: none
//! verdict: javac 25.0.5 accept h=6d018fcf11a37e7a
import module java.sql;
import module java.logging;

class C {}
