val a = 0bz
     // ^^ K00011 binary-prefix-before-letter
       // ^ K01020
val b = 0Bfoo
     // ^^ K00011 binary-prefix-before-f
       // ^^^ K01020
val c = 0b
     // ^^ K00011 bare-binary-prefix
