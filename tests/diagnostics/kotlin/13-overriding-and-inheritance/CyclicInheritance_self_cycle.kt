//! tests: K13001 self-cycle
interface Loop : Loop
       // ^^^^ K13001
