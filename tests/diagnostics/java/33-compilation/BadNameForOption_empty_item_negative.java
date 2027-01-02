//! tests: J33017 empty-item-in-a-module-list
//! source: 27
//! options: --add-modules java.sql,,ALL-SYSTEM --limit-modules java.se,,java.base
//! expect: none
//! verdict: javac 27.0.1.1 accept h=822f049b4638c8e3
class EmptyItem {
}
