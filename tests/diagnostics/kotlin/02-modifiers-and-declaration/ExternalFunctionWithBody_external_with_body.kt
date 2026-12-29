//! verdict: kotlinc 2.4.20 reject h=b757ae11684bf285 EXTERNAL_DECLARATION_CANNOT_HAVE_BODY@2:1 EXTERNAL_DECLARATION_CANNOT_HAVE_BODY@3:1
external fun block() {} //~ K02021 external-with-body
external fun expr(): Int = 1 //~ K02021 external-with-body
