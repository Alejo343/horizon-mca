//! Libros oficiales de lore y guías de MCA Reborn (`ItemsMCA.java` L65-153, `assets/mca_books/lang/*.json`).
//!
//! Todos los textos se resuelven desde `McaLangBank` (`books_es_es.json` / `books_en_us.json`),
//! preservando títulos, autores, número exacto de páginas y temas visuales de cada libro.

use serde::{Deserialize, Serialize};

use crate::catalog::McaLangBank;

/// Tema visual del libro abierto (`ExtendedBookScreen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookTheme {
    /// Pergamino claro clásico (`romance`, `family`, `rose_gold`, `infection`, `supporters`, `letter`).
    #[default]
    Parchment,
    /// Libro oscuro de la Muerte / La Parca (`death`, texto blanco).
    Death,
    /// Plano azul técnico (`blueprint`, texto blanco).
    Blueprint,
    /// Tomo del culto Sirben (`cult_0`, `cult_1`, `cult_2`, `cult_ancient`, tinta rojo oscuro).
    Cult,
}

/// Datos completos de un libro MCA enviados al cliente para abrir `ExtendedBookScreen`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookViewData {
    pub book_id: String,
    pub title: String,
    pub author: String,
    pub theme: BookTheme,
    /// Páginas ya limpias y ordenadas; la página 0 es la portada (`TitlePage`).
    pub pages: Vec<String>,
}

/// Devuelve `true` si el ítem corresponde a alguno de los libros legibles de MCA.
pub fn is_lore_book_item(item_id: &str) -> bool {
    matches!(
        item_id,
        "mca:book_death"
            | "mca:book_romance"
            | "mca:book_family"
            | "mca:book_rose_gold"
            | "mca:book_infection"
            | "mca:book_blueprint"
            | "mca:book_supporters"
            | "mca:book_cult_0"
            | "mca:book_cult_1"
            | "mca:book_cult_2"
            | "mca:book_cult_ancient"
    )
}

/// Elimina códigos heredados de formato Minecraft (`§f`, `§l`, `§r`, etc.) conservando saltos de línea.
pub fn strip_legacy_formatting(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// Construye la vista completa de páginas 1:1 para el libro `item_id` usando `McaLangBank`.
pub fn build_book_view(item_id: &str, lang: &McaLangBank) -> Option<BookViewData> {
    let (book_id, default_title, default_author, theme, page_count): (
        &str,
        &str,
        &str,
        BookTheme,
        usize,
    ) = match item_id {
        "mca:book_death" => ("death", "¡Muerte, y cómo curarla!", "Ozzie el Guerrero", BookTheme::Death, 13),
        "mca:book_romance" => ("romance", "Las relaciones y tú", "Gerry el Bibliotecario", BookTheme::Parchment, 10),
        "mca:book_family" => ("family", "Encargándote de tu familia, Vol. IX", "Leanne la Clérigo", BookTheme::Parchment, 6),
        "mca:book_rose_gold" => ("rose_gold", "Sobre El Oro Rosado", "William el Minero", BookTheme::Parchment, 4),
        "mca:book_infection" => ("infection", "¡Teme a la infección!", "Richard el Loco", BookTheme::Parchment, 6),
        "mca:book_blueprint" => ("blueprint", "Trabajo de Construcción.", "Carl el constructor", BookTheme::Blueprint, 6),
        "mca:book_supporters" => ("supporters", "Libro de colaboradores", "MCA Reborn", BookTheme::Parchment, 0),
        "mca:book_cult_0" => ("cult_0", "Los Sirbens", "Lucas el devoto", BookTheme::Cult, 4),
        "mca:book_cult_1" => ("cult_1", "Los Sirbens", "Evelyn la Buscadora", BookTheme::Cult, 4),
        "mca:book_cult_2" => ("cult_2", "Los Sirbens", "Barnaby el Aventurero", BookTheme::Cult, 4),
        "mca:book_cult_ancient" => ("cult_ancient", "Los antiguos Sirbens", "Los antiguos Sirbens", BookTheme::Cult, 0),
        _ => return None,
    };

    let title_key = format!("item.mca.book_{book_id}");
    let author_key = format!("mca.books.{book_id}.author");

    let title = lang
        .tr(&title_key)
        .map(strip_legacy_formatting)
        .unwrap_or_else(|| default_title.to_owned());
    let author = lang
        .tr(&author_key)
        .map(strip_legacy_formatting)
        .unwrap_or_else(|| default_author.to_owned());

    // Página 0: Portada (`TitlePage`), seguida de las páginas de contenido exactas de `ItemsMCA.java`.
    let mut pages = Vec::new();
    pages.push(format!("{title}\n\npor {author}"));

    if book_id == "supporters" {
        let thanks = lang
            .tr("mca.books.supporters.thanks")
            .map(strip_legacy_formatting)
            .unwrap_or_else(|| "¡Gracias por jugar Minecraft Comes Alive!".to_owned());
        pages.push(
            "Colaboradores de MCA Reborn\n\nConczin, Luke100000, WildBamaBoy, SheWolfDeadly y toda la comunidad traductora y creadora de Minecraft Comes Alive."
                .to_owned(),
        );
        pages.push(format!(
            "{thanks}\n\nPort nativo 1:1 para Horizon 26.3 y Starling Android (GPL-3.0)."
        ));
    } else if book_id == "cult_ancient" {
        pages.push(
            "We are the universe. We are everything you think isn't you. You are looking at us now, through your skin and your eyes. And why does the universe touch your skin, and throw light on you? To see you, player. To know you. And to be known. I shall tell you a story."
                .to_owned(),
        );
    } else {
        for idx in 0..page_count {
            let key = format!("mca.books.{book_id}.{idx}");
            if let Some(raw) = lang.tr(&key) {
                let clean = strip_legacy_formatting(raw).trim().to_owned();
                if !clean.is_empty() {
                    pages.push(clean);
                }
            }
        }
    }

    Some(BookViewData {
        book_id: book_id.to_owned(),
        title,
        author,
        theme,
        pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_romance_book_with_title_and_pages() {
        let mut lang = McaLangBank::default();
        lang.load(&[(
            "mca:books_es_es".to_owned(),
            json!({
                "mca.books.romance.author": "Gerry el Bibliotecario",
                "mca.books.romance.0": "§lIntroducción§r\nHola lector.",
                "mca.books.romance.1": "Página dos."
            }),
        )]);
        let book = build_book_view("mca:book_romance", &lang).expect("book_romance");
        assert_eq!(book.author, "Gerry el Bibliotecario");
        assert_eq!(book.pages.len(), 3);
        assert_eq!(book.pages[1], "Introducción\nHola lector.");
    }
}
