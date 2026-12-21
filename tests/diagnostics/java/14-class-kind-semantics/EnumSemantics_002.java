//! verdict: javac 25.0.5 reject h=fc5fdf49d981c647 compiler.err.enum.types.not.extensible@2:48 compiler.err.cant.inherit.from.final@2:67 compiler.err.enum.types.not.extensible@2:75 compiler.err.cant.inherit.from.final@2:94
enum Suit { HEARTS, SPADES } enum Rank { ACE } class Card extends Suit {} class Deck extends Rank {}
                                                               // ^^^^ J14010 class-extends-enum
                                                               // ^^^^ J13011 enum-implicitly-final
                                                                                          // ^^^^ J14010 class-extends-enum
                                                                                          // ^^^^ J13011 enum-implicitly-final
