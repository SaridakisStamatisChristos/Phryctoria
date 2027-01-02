//! Approved instruction texts. A two-byte code on the air becomes a full message.
//! Sample wording: Civil Protection must approve the real set.

pub struct Instruction {
    pub code: u16,
    pub el: &'static str,
    pub en: &'static str,
}

pub const INSTRUCTIONS: &[Instruction] = &[
    Instruction {
        code: 101,
        el: "Απομακρυνθείτε τώρα προς την ασφαλή κατεύθυνση που ορίζουν οι αρχές.",
        en: "Leave now in the safe direction given by the authorities.",
    },
    Instruction {
        code: 102,
        el: "Μείνετε σε κλειστό χώρο. Κλείστε πόρτες και παράθυρα.",
        en: "Stay indoors. Close doors and windows.",
    },
    Instruction {
        code: 103,
        el: "Μετακινηθείτε σε ψηλότερο σημείο. Μη διασχίζετε χειμάρρους.",
        en: "Move to higher ground. Do not cross flood water.",
    },
    Instruction {
        code: 104,
        el: "Μείνετε σε ανοιχτό χώρο, μακριά από κτίρια και καλώδια.",
        en: "Stay in the open, away from buildings and cables.",
    },
    Instruction {
        code: 105,
        el: "Πηγαίνετε στο σημείο συγκέντρωσης.",
        en: "Go to the assembly point.",
    },
    Instruction {
        code: 106,
        el: "Μπείτε αμέσως σε κτίριο και μείνετε μέσα. Κλείστε πόρτες, παράθυρα και εξαερισμό. Μην πάρετε δισκία ιωδίου χωρίς οδηγία των αρχών.",
        en: "Go inside a building now and stay there. Close doors, windows and ventilation. Take no iodine tablets unless the authorities tell you to.",
    },
    Instruction {
        code: 199,
        el: "Ο συναγερμός έληξε.",
        en: "The alert is over.",
    },
];

pub fn lookup(code: u16) -> Option<&'static Instruction> {
    INSTRUCTIONS.iter().find(|i| i.code == code)
}
