//! verdict: kotlinc 2.4.20 accept h=a914144c3224cd10
//! tests: K06012 binary-constructor
//! expect: none
import java.io.File

val makeFile: (String) -> File = ::File
