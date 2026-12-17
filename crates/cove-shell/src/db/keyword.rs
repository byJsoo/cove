//! Port of the upstream keyword grammar and SQL predicate compiler in
//! `apps/desktop/src/main/core/keyword-query.ts`.
//!
//! The FTS query string is always bound as a parameter. Folder and extension
//! scopes deliberately use the same SQL complement path as upstream because
//! they are not ordinary indexed FTS columns.

use rusqlite::types::Value as SqlValue;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeywordScope {
    Title,
    Description,
    Creator,
    Tags,
    Notes,
    Url,
    Folder,
    FolderDescription,
    Extension,
    Annotation,
}

impl KeywordScope {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "title" => Some(Self::Title),
            "description" => Some(Self::Description),
            "creator" => Some(Self::Creator),
            "tags" => Some(Self::Tags),
            "notes" => Some(Self::Notes),
            "url" => Some(Self::Url),
            "folder" => Some(Self::Folder),
            "folder-description" => Some(Self::FolderDescription),
            "extension" => Some(Self::Extension),
            "annotation" => Some(Self::Annotation),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Term {
    value: String,
    phrase: bool,
    scope: Option<KeywordScope>,
}

#[derive(Clone, Debug, PartialEq)]
enum Keyword {
    Term(Term),
    Not(Box<Keyword>),
    And(Box<Keyword>, Box<Keyword>),
    Or(Box<Keyword>, Box<Keyword>),
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Term(Term),
    And,
    Or,
    Not,
    Open,
    Close,
}

fn tokenize(query: &str) -> Result<Vec<Token>, String> {
    if query.len() > 4096 {
        return Err("Search is too long.".into());
    }
    let chars = query.chars().collect::<Vec<_>>();
    let mut tokens = Vec::new();
    let mut offset = 0usize;
    while offset < chars.len() {
        let char = chars[offset];
        if char.is_whitespace() {
            offset += 1;
            continue;
        }
        let token = if char == '(' || char == ')' || char == '-' {
            offset += 1;
            match char {
                '(' => Token::Open,
                ')' => Token::Close,
                _ => Token::Not,
            }
        } else if chars.get(offset..offset + 2) == Some(['|', '|'].as_slice()) {
            offset += 2;
            Token::Or
        } else {
            let mut scope_end = offset;
            while chars
                .get(scope_end)
                .is_some_and(|char| char.is_alphabetic() || *char == '-')
            {
                scope_end += 1;
            }
            let scope = if chars.get(scope_end) == Some(&':') && scope_end > offset {
                let raw = chars[offset..scope_end]
                    .iter()
                    .collect::<String>()
                    .to_lowercase();
                KeywordScope::parse(&raw)
            } else {
                None
            };
            if scope.is_some() {
                offset = scope_end + 1;
            }
            let phrase = chars.get(offset) == Some(&'"');
            if phrase {
                offset += 1;
            }
            let mut value = String::new();
            while offset < chars.len() {
                let current = chars[offset];
                if phrase && current == '"' {
                    offset += 1;
                    break;
                }
                if !phrase
                    && (current.is_whitespace()
                        || current == '('
                        || current == ')'
                        || chars.get(offset..offset + 2) == Some(['|', '|'].as_slice()))
                {
                    break;
                }
                if phrase
                    && current == '\\'
                    && matches!(chars.get(offset + 1), Some('"') | Some('\\'))
                {
                    offset += 1;
                }
                if let Some(current) = chars.get(offset) {
                    value.push(*current);
                    offset += 1;
                }
            }
            let value = value.replace('*', "").trim().to_string();
            if matches!(value.as_str(), "AND" | "OR" | "NOT") && !phrase {
                match value.as_str() {
                    "AND" => Token::And,
                    "OR" => Token::Or,
                    _ => Token::Not,
                }
            } else if value.chars().any(|char| char.is_alphanumeric()) {
                Token::Term(Term {
                    value,
                    phrase,
                    scope: scope.clone(),
                })
            } else {
                continue;
            }
        };
        tokens.push(token);
        if tokens.len() > 128 {
            return Err("Search has too many conditions.".into());
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    mode_any: bool,
    position: usize,
    depth: usize,
}

impl Parser {
    fn starts_operand(&self) -> bool {
        matches!(
            self.tokens.get(self.position),
            Some(Token::Term(_) | Token::Not | Token::Open)
        )
    }

    fn operand(&mut self) -> Result<Keyword, String> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("Search groups are nested too deeply.".into());
        }
        let token = self.tokens.get(self.position).cloned();
        self.position += 1;
        let result = match token {
            Some(Token::Term(term)) => Keyword::Term(term),
            Some(Token::Not) => Keyword::Not(Box::new(self.operand()?)),
            Some(Token::Open) => {
                let result = self.disjunction()?;
                if !matches!(self.tokens.get(self.position), Some(Token::Close)) {
                    return Err("Close the search group with a parenthesis.".into());
                }
                self.position += 1;
                result
            }
            _ => return Err("Enter a keyword after the search operator.".into()),
        };
        self.depth -= 1;
        Ok(result)
    }

    fn conjunction(&mut self) -> Result<Keyword, String> {
        let mut left = self.operand()?;
        while matches!(self.tokens.get(self.position), Some(Token::And))
            || (!self.mode_any && self.starts_operand())
        {
            if matches!(self.tokens.get(self.position), Some(Token::And)) {
                self.position += 1;
            }
            left = Keyword::And(Box::new(left), Box::new(self.operand()?));
        }
        Ok(left)
    }

    fn disjunction(&mut self) -> Result<Keyword, String> {
        let mut left = self.conjunction()?;
        while matches!(self.tokens.get(self.position), Some(Token::Or))
            || (self.mode_any && self.starts_operand())
        {
            if matches!(self.tokens.get(self.position), Some(Token::Or)) {
                self.position += 1;
            }
            left = Keyword::Or(Box::new(left), Box::new(self.conjunction()?));
        }
        Ok(left)
    }
}

fn parse(query: &str, mode: &str) -> Result<Option<Keyword>, String> {
    let tokens = tokenize(query)?;
    let mut parser = Parser {
        tokens,
        mode_any: mode == "any",
        position: 0,
        depth: 0,
    };
    if parser.tokens.is_empty() {
        return Ok(None);
    }
    let result = parser.disjunction()?;
    if parser.position != parser.tokens.len() {
        return Err("Unexpected search operator or parenthesis.".into());
    }
    Ok(Some(result))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sql {
    pub(crate) text: String,
    pub(crate) params: Vec<SqlValue>,
}

impl Sql {
    fn new(text: impl Into<String>, params: Vec<SqlValue>) -> Self {
        Self {
            text: text.into(),
            params,
        }
    }

    fn or(parts: Vec<Sql>) -> Sql {
        if parts.len() == 1 {
            return parts.into_iter().next().expect("one part");
        }
        let mut text = String::from("(");
        let mut params = Vec::new();
        for (index, part) in parts.into_iter().enumerate() {
            if index > 0 {
                text.push_str(" or ");
            }
            text.push_str(&part.text);
            params.extend(part.params);
        }
        text.push(')');
        Sql { text, params }
    }
}

fn term_query(term: &Term) -> String {
    let escaped = term.value.replace('"', "\"\"");
    let value = format!("\"{escaped}\"{}", if term.phrase { "" } else { "*" });
    let column = match term.scope {
        Some(KeywordScope::Title) => Some("title"),
        Some(KeywordScope::Description) => Some("description"),
        Some(KeywordScope::Creator) => Some("author"),
        Some(KeywordScope::Tags) => Some("tag_names"),
        Some(KeywordScope::Notes) | Some(KeywordScope::Annotation) => Some("notes"),
        Some(KeywordScope::Url) => Some("url"),
        _ => None,
    };
    if let Some(column) = column {
        format!("{column} : {value}")
    } else {
        value
    }
}

fn locked_note_where() -> Sql {
    Sql::new(
        "exists (select 1 from json_each(saves.files) as locked_file \
         where json_extract(locked_file.value, '$.kind') = ?)",
        vec![SqlValue::Text("locked_note".into())],
    )
}

fn compile_term(term: &Term, scope: Option<KeywordScope>) -> Sql {
    let scope = scope.or_else(|| term.scope.clone());
    if scope.is_none() {
        let indexed = Sql::new(
            "saves.id in (select id from saves_fts where saves_fts match ?)",
            vec![SqlValue::Text(term_query(term))],
        );
        let mut kept = Sql::new(
            "saves.id in (select source_id from excerpts_fts where excerpts_fts match ?)",
            vec![SqlValue::Text(term_query(term))],
        );
        let locked = locked_note_where();
        kept.text = format!("(({}) and not ({}))", kept.text, locked.text);
        kept.params.extend(locked.params);
        return Sql::or(vec![
            indexed,
            kept,
            compile_term(term, Some(KeywordScope::Folder)),
            compile_term(term, Some(KeywordScope::FolderDescription)),
            compile_term(term, Some(KeywordScope::Extension)),
        ]);
    }

    match scope {
        Some(KeywordScope::Folder | KeywordScope::FolderDescription) => {
            let column = if scope == Some(KeywordScope::Folder) {
                "folders.name"
            } else {
                "folder_metadata.description"
            };
            let value = format!("%{}%", term.value.to_lowercase());
            Sql::new(
                format!(
                    "exists (select 1 from save_folders \
                     inner join folders on folders.id = save_folders.folder_id \
                     left join folder_metadata on folder_metadata.folder_id = folders.id \
                     where save_folders.save_id = saves.id \
                     and lower(coalesce({column}, '')) like ?)"
                ),
                vec![SqlValue::Text(value)],
            )
        }
        Some(KeywordScope::Extension) => Sql::new(
            "exists (select 1 from json_each(saves.files) \
             where lower(json_extract(value, '$.path')) like ?)",
            vec![SqlValue::Text(format!("%.{}%", term.value.to_lowercase()))],
        ),
        Some(_) => Sql::new(
            "saves.id in (select id from saves_fts where saves_fts match ?)",
            vec![SqlValue::Text(term_query(&Term {
                scope: scope.clone(),
                ..term.clone()
            }))],
        ),
        None => unreachable!(),
    }
}

fn compile(node: &Keyword, scopes: Option<&[KeywordScope]>) -> Sql {
    match node {
        Keyword::Term(term) => {
            if let Some(explicit) = &term.scope {
                compile_term(term, Some(explicit.clone()))
            } else if let Some(selected) = scopes.filter(|selected| !selected.is_empty()) {
                let parts = selected
                    .iter()
                    .map(|scope| compile_term(term, Some(scope.clone())))
                    .collect();
                Sql::or(parts)
            } else {
                compile_term(term, None)
            }
        }
        Keyword::Not(child) => {
            let compiled = compile(child, scopes);
            Sql {
                text: format!("not ({})", compiled.text),
                params: compiled.params,
            }
        }
        Keyword::And(left, right) => {
            let left = compile(left, scopes);
            let right = compile(right, scopes);
            let mut params = left.params;
            params.extend(right.params);
            Sql {
                text: format!("({}) and ({})", left.text, right.text),
                params,
            }
        }
        Keyword::Or(left, right) => {
            let left = compile(left, scopes);
            let right = compile(right, scopes);
            let mut params = left.params;
            params.extend(right.params);
            Sql {
                text: format!("({}) or ({})", left.text, right.text),
                params,
            }
        }
    }
}

/** Compiles the complete keyword predicate. `mode` is upstream's `all`/`any`
 * parameter; callers pass scopes only when a UI field narrows unscoped terms. */
pub(crate) fn compile_keyword_where(
    query: &str,
    mode: &str,
    scopes: Option<&[KeywordScope]>,
) -> Result<Option<Sql>, String> {
    let Some(tree) = parse(query, mode)? else {
        return Ok(None);
    };
    let compiled = compile(&tree, scopes);
    Ok(Some(Sql {
        text: format!("({})", compiled.text),
        params: compiled.params,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile_query(query: &str) -> Sql {
        compile_keyword_where(query, "all", None)
            .expect("keyword query compiles")
            .expect("nonempty keyword query")
    }

    #[test]
    fn tokenizes_plain_phrase_scoped_and_operator_terms() {
        assert_eq!(
            tokenize("Suspiria \"cat food\" title:design -black").unwrap(),
            vec![
                Token::Term(Term {
                    value: "Suspiria".into(),
                    phrase: false,
                    scope: None,
                }),
                Token::Term(Term {
                    value: "cat food".into(),
                    phrase: true,
                    scope: None,
                }),
                Token::Term(Term {
                    value: "design".into(),
                    phrase: false,
                    scope: Some(KeywordScope::Title),
                }),
                Token::Not,
                Token::Term(Term {
                    value: "black".into(),
                    phrase: false,
                    scope: None,
                }),
            ],
        );
    }

    #[test]
    fn compiles_indexed_scopes_to_fts_parameters() {
        let sql = compile_query("title:\"cat food\" tags:design creator:ada");
        assert!(sql.text.contains("saves_fts match ?"));
        assert_eq!(
            sql.params,
            vec![
                SqlValue::Text("title : \"cat food\"".into()),
                SqlValue::Text("tag_names : \"design\"*".into()),
                SqlValue::Text("author : \"ada\"*".into()),
            ],
        );
    }

    #[test]
    fn compiles_unscoped_terms_through_all_upstream_complements() {
        let sql = compile_query("reference");
        assert!(sql.text.contains("select id from saves_fts"));
        assert!(sql.text.contains("select source_id from excerpts_fts"));
        assert!(sql.text.contains("save_folders"));
        assert!(sql.text.contains("json_each(saves.files)"));
        assert_eq!(
            sql.params,
            vec![
                SqlValue::Text("\"reference\"*".into()),
                SqlValue::Text("\"reference\"*".into()),
                SqlValue::Text("locked_note".into()),
                SqlValue::Text("%reference%".into()),
                SqlValue::Text("%reference%".into()),
                SqlValue::Text("%.reference%".into()),
            ],
        );
    }

    #[test]
    fn compiles_folder_scopes_through_membership_sql() {
        let sql = compile_query("folder:\"Reference Images\" folder-description:client");
        assert!(sql.text.contains("folder_metadata"));
        assert_eq!(
            sql.params,
            vec![
                SqlValue::Text("%reference images%".into()),
                SqlValue::Text("%client%".into()),
            ],
        );
    }

    #[test]
    fn rejects_incomplete_logic_and_caps_depth() {
        for query in ["cat OR", "(cat dog", "cat)", "cat AND OR dog"] {
            assert!(
                compile_keyword_where(query, "all", None).is_err(),
                "{query}"
            );
        }
        let nested = format!("{}cat{}", "(".repeat(33), ")".repeat(33));
        assert!(compile_keyword_where(&nested, "all", None).is_err());
        assert!(
            compile_keyword_where(" ", "all", None)
                .expect("blank query compiles")
                .is_none()
        );
    }
}
