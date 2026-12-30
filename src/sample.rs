//! What an archive without any character shows until the first one is added.

use archive::{Character, Collection};

struct Sample {
    name: &'static str,
    title: &'static str,
    tags: &'static [&'static str],
    dna: &'static str,
    note: &'static str,
    /// They are shown as silhouettes.
    portraits: usize,
}

const SAMPLES: [Sample; 6] = [
    Sample {
        name: "Astrid of the White Coast",
        title: "Fjord Queen · 867",
        tags: &["norse", "ruler", "winter"],
        dna: "gene_eye = { \"eye_blue\" 1 \"eye_blue\" 1 }\nbody = { \"body_female\" 1 }",
        note: "A severe northern silhouette with a softer court expression.",
        portraits: 3,
    },
    Sample {
        name: "Sigurd the Red",
        title: "Jarl of Orkney · 912",
        tags: &["norse", "warrior"],
        dna: "gene_hair = { \"hair_red\" 1 \"hair_red\" 1 }\nbody = { \"body_male\" 1 }",
        note: "Built for a dynasty founder portrait set.",
        portraits: 2,
    },
    Sample {
        name: "Matilda di Canossa",
        title: "Countess of Tuscany · 1066",
        tags: &["italian", "noble", "historical"],
        dna: "gene_eye = { \"eye_green\" 1 \"eye_green\" 1 }\nbody = { \"body_female\" 1 }",
        note: "Warm, direct gaze; strong candidate for a historical pack.",
        portraits: 4,
    },
    Sample {
        name: "Yusuf al-Mustansir",
        title: "Emir of Tlemcen · 867",
        tags: &["maghrebi", "scholar"],
        dna: "gene_hair = { \"hair_black\" 1 \"hair_black\" 1 }",
        note: "Needs a final portrait crop and a second age variant.",
        portraits: 1,
    },
    Sample {
        name: "Ragnhild the Far-Sighted",
        title: "Seer of Jutland · 940",
        tags: &["norse", "mystic"],
        dna: "gene_eye = { \"eye_gray\" 1 \"eye_gray\" 1 }",
        note: "Quiet portrait with a memorable profile.",
        portraits: 2,
    },
    Sample {
        name: "Theodora Komnene",
        title: "Princess of Trebizond · 1121",
        tags: &["byzantine", "court"],
        dna: "gene_eye = { \"eye_brown\" 1 \"eye_brown\" 1 }",
        note: "The anchor character for the eastern court collection.",
        portraits: 5,
    },
];

pub fn collection() -> Collection {
    let mut collection = Collection::new("The Court of Oddities");
    let characters = SAMPLES.iter().map(|sample| Character {
        title: sample.title.into(),
        tags: sample.tags.iter().map(|&tag| tag.into()).collect(),
        note: sample.note.into(),
        images: vec![String::new(); sample.portraits],
        created: None,
        modified: None,
        ..Character::new(sample.name, sample.dna)
    });
    collection.characters = characters.collect();
    collection
}
