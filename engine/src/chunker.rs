const ABBREVIATIONS: &[&str] = &[
    "sr", "sra", "srs", "sras", "dr", "dra", "drs", "dras", "srta", "ud", "uds", "pag", "pág",
];

/// Acumula deltas de texto y devuelve frases completas.
#[derive(Default)]
pub struct SentenceChunker {
    buf: String,
}

fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

impl SentenceChunker {
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let chars: Vec<(usize, char)> = self.buf.char_indices().collect();
        let mut out = Vec::new();
        let mut start = 0; // byte index donde empieza la frase pendiente
        let mut i = 0;
        while i < chars.len() {
            let (_, c) = chars[i];
            if !is_terminator(c) && c != '\n' {
                i += 1;
                continue;
            }
            // Fin de la corrida de terminadores ("..." o "?!").
            let mut last = i;
            if c != '\n' {
                while last + 1 < chars.len() && is_terminator(chars[last + 1].1) {
                    last += 1;
                }
            }
            let next = chars.get(last + 1).map(|&(_, ch)| ch);
            let is_boundary = match next {
                Some(n) if !n.is_whitespace() => false,
                _ if c == '.' && last == i && is_abbreviation(&chars[..i]) => false,
                // Al final del buffer esperamos: "3." puede seguir con "5".
                None if c == '.' && i > 0 && chars[i - 1].1.is_ascii_digit() => false,
                _ => true,
            };

            if is_boundary {
                let end = chars.get(last + 1).map_or(self.buf.len(), |&(p, _)| p);
                let sentence = self.buf[start..end].trim();
                if !sentence.is_empty() {
                    out.push(sentence.to_string());
                }
                start = end;
            }
            i = last + 1;
        }
        self.buf.drain(..start);
        out
    }

    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.buf);
        let rest = rest.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    }
}

fn is_abbreviation(before: &[(usize, char)]) -> bool {
    let word: String = before
        .iter()
        .rev()
        .take_while(|(_, c)| c.is_alphabetic())
        .map(|(_, c)| c.to_lowercase().next().unwrap_or(*c))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    ABBREVIATIONS.contains(&word.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunker_frase_simple() {
        let mut c = SentenceChunker::default();
        assert_eq!(c.push("Hola mundo. Adios"), vec!["Hola mundo."]);
        assert_eq!(c.finish(), Some("Adios".to_string()));
    }

    #[test]
    fn chunker_token_cortado() {
        let mut c = SentenceChunker::default();
        assert!(c.push("Hola mu").is_empty());
        assert_eq!(c.push("ndo."), vec!["Hola mundo."]);
    }

    #[test]
    fn chunker_decimal_no_corta() {
        let mut c = SentenceChunker::default();
        assert!(c.push("Mide 3.").is_empty());
        assert_eq!(c.push("5 metros. "), vec!["Mide 3.5 metros."]);
    }

    #[test]
    fn chunker_abreviatura_no_corta() {
        let mut c = SentenceChunker::default();
        assert_eq!(c.push("El Dr. Perez llego. Bien"), vec!["El Dr. Perez llego."]);
    }

    #[test]
    fn chunker_resto_en_finish() {
        let mut c = SentenceChunker::default();
        assert!(c.push("Sin cierre").is_empty());
        assert_eq!(c.finish(), Some("Sin cierre".to_string()));
        assert_eq!(c.finish(), None);
    }
}
