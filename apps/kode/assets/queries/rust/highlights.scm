; Rust highlight query captures (compatible with tree-sitter and query_map)
(line_comment) @comment
(block_comment) @comment
(string_literal) @string
(raw_string_literal) @string
(char_literal) @string
(integer_literal) @number
(float_literal) @number
(boolean_literal) @keyword
(type_identifier) @type
(primitive_type) @type
(function_item name: (identifier) @function)
(macro_invocation macro: (identifier) @function.macro)
(attribute_item) @attribute
(identifier) @variable
(mutable_specifier) @keyword
["fn" "let" "pub" "impl" "struct" "enum" "trait" "match" "if" "else" "for" "while" "loop" "return" "use" "mod" "const" "static" "async" "where"] @keyword
