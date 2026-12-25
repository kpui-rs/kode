; C highlight query captures (compatible with tree-sitter and query_map)
(comment) @comment
(string_literal) @string
(char_literal) @string
(system_lib_string) @string
(number_literal) @number
(type_identifier) @type
(primitive_type) @type
(sized_type_specifier) @type
(function_declarator declarator: (identifier) @function)
(preproc_directive) @keyword
["auto" "break" "case" "const" "continue" "default" "do" "else" "enum" "extern" "for" "goto" "if" "inline" "register" "restrict" "return" "sizeof" "static" "struct" "switch" "typedef" "union" "volatile" "while"] @keyword
