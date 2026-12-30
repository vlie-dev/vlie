//! verdict: kotlinc 2.5.0 reject h=b8d7040339052638 INVISIBLE_REFERENCE@3:25
//! tests: K04002 private-binary-import
import java.lang.System.props //~ K04002
