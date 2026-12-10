use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Error, Here, Initial, SchemaOnly, Where};
use proseframe::engine::{ClipboardPayload, Command, Placed};
use proseframe::model::{
    Block, Fragment, Mark, ModelError, PlaceError, Schema, Span, builtin, testing,
};

use super::places::insert_at_start;
use super::{TYPING, block_on, handle, ids, profile, session, texts, undo};
use crate::engine::common::editors::every_block;
use proseframe::document::Profile;

fn stale(e: &Error) -> bool {
    matches!(
        e,
        Error::Model(ModelError::Place(PlaceError::Changed { .. }))
    )
}

#[test]
fn deleting_every_match_of_a_word_in_one_edit_lands_right_in_any_order() {
    type Order = fn(&mut Vec<usize>);
    let orders: [(&str, Order); 3] = [
        ("front to back", |_| {}),
        ("back to front", |o| o.reverse()),
        ("middle out", |o| o.swap(0, 2)),
    ];
    for (case, order) in orders {
        let (doc, _clock) = handle(&["um, née um", "drum um so"]);
        let hits = doc.read(|r| r.find_all("um")).unwrap();
        let mut picked: Vec<usize> = (0..hits.len()).collect();
        order(&mut picked);
        doc.edit(EditOptions::undoable("Remove the fillers"), |w| {
            for &i in &picked {
                w.delete(&hits[i])?;
            }
            Ok::<_, Error>(())
        })
        .unwrap();
        assert_eq!(texts(&doc), [", née ", "dr  so"], "{case}");
        assert!(undo(&doc), "{case}");
        assert_eq!(
            texts(&doc),
            ["um, née um", "drum um so"],
            "{case}: one undo entry"
        );
    }
}

#[test]
fn outside_one_edit_the_second_delete_in_a_paragraph_is_refused_never_misplaced() {
    let (doc, _clock) = handle(&["um, née um", "drum"]);
    let hits = doc.read(|r| r.find_all("um")).unwrap();
    for hit in &hits[..1] {
        doc.edit(EditOptions::undoable("Remove a filler"), |w| w.delete(hit))
            .unwrap();
    }
    let refused = doc
        .edit(EditOptions::undoable("Remove a filler"), |w| {
            w.delete(&hits[1])
        })
        .unwrap_err();
    assert!(stale(&refused), "{refused:?}");
    doc.edit(EditOptions::undoable("Remove a filler"), |w| {
        w.delete(&hits[2])
    })
    .unwrap();
    assert_eq!(texts(&doc), [", née um", "dr"]);
}

#[test]
fn a_place_read_before_an_edit_moves_through_its_splits_and_joins() {
    let (doc, _clock) = handle(&["late planting by the gate"]);
    let (by, gate) = doc
        .read(|r| (r.find(" by").unwrap(), r.find("gate").unwrap()))
        .unwrap();
    doc.edit(EditOptions::undoable("Rework"), |w| {
        let second = w.split(by.start(), Block::new(builtin::PARAGRAPH))?;
        w.insert(gate.start(), "old ")?;
        w.insert(by.start(), ",")?;
        let met = w.join(&second)?;
        assert_eq!(met.offset(), "late planting,".chars().count());
        w.insert(gate.end(), "post")
    })
    .unwrap();
    assert_eq!(texts(&doc), ["late planting, by the old gatepost"]);
}

#[test]
fn a_place_inside_text_the_edit_removed_is_refused() {
    let (doc, _clock) = handle(&["the old gate", "frost"]);
    let old = doc.read(|r| r.find("old gate").unwrap()).unwrap();
    let inside = doc
        .read(|r| r.first_block().at(old.start().offset() + 2).unwrap())
        .unwrap();
    let refused = doc
        .edit(EditOptions::undoable("Rework"), |w| {
            w.delete(&old)?;
            w.insert(&inside, "x")
        })
        .unwrap_err();
    assert!(
        matches!(
            refused,
            Error::Model(ModelError::Place(PlaceError::Gone { .. }))
        ),
        "{refused:?}"
    );
    let first = doc.read(|r| r.first_block().id().clone()).unwrap();
    let refused = doc
        .edit(EditOptions::undoable("Rework"), |w| {
            w.remove_block(&first)?;
            w.insert(old.end(), "x")
        })
        .unwrap_err();
    assert!(
        matches!(refused, Error::Model(ModelError::Place(_))),
        "{refused:?}"
    );
    assert_eq!(texts(&doc), ["the old gate", "frost"]);
    let (first, frost) = doc
        .read(|r| (r.first_block().id().clone(), r.find("frost").unwrap()))
        .unwrap();
    doc.edit(EditOptions::undoable("Rework"), |w| {
        w.remove_block(&first)?;
        w.insert(frost.end(), "s")
    })
    .unwrap();
    assert_eq!(texts(&doc), ["frosts"]);
}

#[test]
fn the_first_blocks_removed_top_down_in_one_edit_each_go() {
    let (doc, _clock) = handle(&["one", "two", "three", "four"]);
    let cut = ids(&doc);
    doc.edit(EditOptions::undoable("Cut"), |w| {
        for id in &cut[..3] {
            w.remove_block(id)?;
        }
        Ok::<_, Error>(())
    })
    .unwrap();
    assert_eq!(texts(&doc), ["four"]);
    assert_eq!(ids(&doc), &cut[3..]);
}

#[test]
fn each_write_answers_where_its_text_went() {
    let (doc, _clock) = handle(&["We planted", "Check"]);
    doc.edit(EditOptions::undoable("Write"), |w| {
        let late = w.insert(&w.read().first_block().end(), " late")?;
        assert_eq!(w.read().text_of(&late).as_deref(), Ok(" late"));
        w.format(&late, &Mark::flag(builtin::BOLD), true)?;
        let check = w.read().find("Check").unwrap();
        let line = w.replace(&check, "Check the line")?;
        assert_eq!(w.read().text_of(&line).as_deref(), Ok("Check the line"));
        let at = w.delete(&w.read().find(" the").unwrap())?;
        assert_eq!(
            w.read()
                .text_of(&w.read().range(&at, &w.read().end())?)
                .as_deref(),
            Ok(" line")
        );
        let split = w.split(&at, Block::new(builtin::PARAGRAPH))?;
        assert_eq!(
            w.read()
                .block(&split)
                .map(|b| b.text().to_owned())
                .as_deref(),
            Some(" line")
        );
        let fragment = Fragment::build(|f| {
            f.paragraph().text("one");
            f.paragraph().text("two");
        });
        let went = w.insert_fragment(w.read().find("Check").unwrap().end(), &fragment)?;
        assert_eq!(w.read().text_of(&went).as_deref(), Ok("one\ntwo"));
        let first = w.read().first_block().id().clone();
        let ids = w.insert_blocks(Where::After(first), &fragment)?;
        let made: Vec<_> = ids
            .iter()
            .map(|id| w.read().block(id).unwrap().text().to_owned())
            .collect();
        assert_eq!(made, ["one", "two"]);
        Ok::<_, Error>(())
    })
    .unwrap();
    assert_eq!(
        texts(&doc),
        ["We planted late", "one", "two", "Checkone", "two", " line"]
    );
    let bold = doc
        .read(|r| {
            let late = r.find("late").unwrap();
            r.marks_at(late.start())
                .unwrap()
                .contains(&Mark::flag(builtin::BOLD))
        })
        .unwrap();
    assert!(bold);
}

#[test]
fn a_saved_range_is_given_and_read_back_as_a_text_range() {
    let (doc, _clock) = handle(&["frost line", "late planting"]);
    doc.edit(EditOptions::undoable("Note"), |w| {
        let late = w.read().find("late").unwrap();
        w.save_range("note-1", &late)
    })
    .unwrap();
    let line = doc.read(|r| r.find("line").unwrap()).unwrap();
    insert_at_start(&doc, &line, "the ");
    let read = doc
        .read(|r| {
            let saved = r.saved_range("note-1").unwrap();
            let all = r.saved_ranges();
            (r.text_of(&saved), all.len())
        })
        .unwrap();
    assert_eq!(read, (Ok("late".to_owned()), 1));
}

#[test]
fn a_write_after_a_teammates_change_to_its_paragraph_is_refused() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (doc, _clock) = handle(&["frost line", "late planting"]);
    let (line, late) = doc
        .read(|r| (r.find("line").unwrap(), r.find("late").unwrap()))
        .unwrap();
    let teammate = doc.fork(session().0).unwrap();
    insert_at_start(&teammate, &late, "very ");
    block_on(doc.receive(&teammate.replica_packet().unwrap(), Here)).unwrap();
    let refused = doc
        .edit(EditOptions::undoable("Stress"), |w| {
            w.insert(late.end(), "!")
        })
        .unwrap_err();
    assert!(stale(&refused), "{refused:?}");
    doc.edit(EditOptions::undoable("Stress"), |w| {
        w.insert(line.end(), "!")
    })
    .unwrap();
    assert_eq!(texts(&doc), ["frost line!", "very late planting"]);
}

fn callout() -> Fragment {
    Fragment::build(|f| {
        f.block(Block::new("callout")).text("Check the line");
    })
}

#[test]
fn code_that_writes_a_block_type_the_schema_does_not_know_is_refused_while_the_same_paste_fits() {
    let refused = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session().0,
        Initial::new().content(callout()),
    )
    .unwrap_err();
    assert!(
        matches!(refused, Error::Model(ModelError::Schema(_))),
        "{refused:?}"
    );

    let (doc, _clock) = handle(&["frost"]);
    let first = doc.read(|r| r.first_block().id().clone()).unwrap();
    for refused in [
        doc.edit(EditOptions::undoable("Import"), |w| {
            w.insert_fragment(&w.read().end(), &callout()).map(drop)
        }),
        doc.edit(EditOptions::undoable("Import"), |w| {
            w.insert_blocks(Where::After(first.clone()), &callout())
                .map(drop)
        }),
        doc.edit(EditOptions::undoable("Import"), |w| {
            w.insert_blocks(Where::After(first.clone()), &SchemaOnly(&callout()))
                .map(drop)
        }),
        doc.edit(EditOptions::undoable("Import"), |w| {
            w.split(&w.read().end(), Block::new("callout")).map(drop)
        }),
    ] {
        let refused = refused.unwrap_err();
        assert!(
            matches!(refused, Error::Model(ModelError::Schema(_))),
            "{refused:?}"
        );
    }
    assert_eq!(texts(&doc), ["frost"]);

    let end = doc.read(|r| r.end()).unwrap();
    doc.execute(Placed::MoveTo {
        place: end,
        extend: false,
    })
    .unwrap();
    let paste = ClipboardPayload {
        text: "Check the line".into(),
        fragment: Some(callout()),
        html: None,
    };
    assert!(doc.execute(Command::Paste(paste)).unwrap().is_applied());
    assert_eq!(texts(&doc), ["frostCheck the line"]);
}

#[test]
fn a_document_built_in_one_call_holds_its_content_and_has_no_undo_entry_or_change() {
    let quote = Block::from(proseframe::model::BlockType::Blockquote);
    let content = Fragment::build(|f| {
        f.heading(1, "Frost dates");
        f.paragraph()
            .text("We planted ")
            .bold("late")
            .text(" this year.");
        f.block(quote.clone()).text("Check the line.");
    });
    let doc = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session().0,
        Initial::new().content(content),
    )
    .unwrap();
    assert_eq!(
        texts(&doc),
        [
            "Frost dates",
            "We planted late this year.",
            "Check the line."
        ]
    );
    doc.read(|r| {
        let kinds: Vec<Block> = r.blocks().map(|b| b.kind().clone()).collect();
        let heading = Block::new(builtin::HEADING).with_attr("level", 1i64);
        assert_eq!(
            kinds,
            [heading, Block::new(builtin::PARAGRAPH), quote.clone()]
        );
        let late = r.find("late").unwrap();
        assert!(
            r.marks_at(late.start())
                .unwrap()
                .contains(&Mark::flag(builtin::BOLD))
        );
        assert!(
            r.marks_at(r.find("this").unwrap().start())
                .unwrap()
                .is_empty()
        );
        assert!(!r.can_undo());
        assert!(!r.has_changes());
    })
    .unwrap();
}

#[test]
fn a_command_given_places_runs_as_its_flat_twin_and_is_refused_once_a_place_is_stale() {
    let (doc, _clock) = handle(&["frost line", "late planting"]);
    let (frost, late) = doc
        .read(|r| (r.find("frost ").unwrap(), r.find("late").unwrap()))
        .unwrap();
    let at = Placed::MoveTo {
        place: late.end().clone(),
        extend: false,
    };
    assert!(doc.can(&at.clone().into()).unwrap());
    assert!(doc.execute(at).unwrap().is_applied());
    let typed = doc.execute(Command::InsertText("r".into())).unwrap();
    assert!(typed.is_applied());
    assert_eq!(texts(&doc), ["frost line", "later planting"]);

    let gone = Placed::DeleteVisibleText(late.clone());
    assert!(!doc.can(&gone.clone().into()).unwrap());
    let refused = doc.execute(gone).unwrap_err();
    assert!(stale(&refused), "{refused:?}");
    assert!(
        doc.execute(Placed::DeleteVisibleText(frost))
            .unwrap()
            .is_applied()
    );
    assert_eq!(texts(&doc), ["line", "later planting"]);
}

#[test]
fn html_turns_into_a_fragment_that_code_writes_in_one_call() {
    let (doc, _clock) = handle(&["frost"]);
    let html = "<p>One <strong>bold</strong> thought.</p><p>Second line.</p>";
    let content = proseframe::engine::from_html(html, &Schema::builtin());
    let first = doc.read(|r| r.first_block().id().clone()).unwrap();
    doc.edit(EditOptions::undoable("Import"), |w| {
        w.insert_blocks(Where::After(first), &content)
    })
    .unwrap();
    assert_eq!(texts(&doc), ["frost", "One bold thought.", "Second line."]);
    let bold = doc
        .read(|r| r.marks_at(r.find("bold").unwrap().start()).unwrap())
        .unwrap();
    assert!(bold.contains(&Mark::flag(builtin::BOLD)));
}

fn frost_table_content() -> Fragment {
    Fragment::build(|f| {
        f.paragraph().text("before");
        f.table(|t| {
            t.row(|r| {
                r.header(|c| {
                    c.paragraph().text("Plot");
                    c.width(120);
                });
                r.header(|c| {
                    c.paragraph().text("Dates");
                    c.colspan(2);
                });
            });
            t.row(|r| {
                r.cell(|c| {
                    c.paragraph().text("North");
                    c.rowspan(2);
                });
                r.cell(|c| {
                    c.paragraph().text("May ").bold("3");
                });
                r.cell(|c| {
                    c.paragraph().text("Jun 1");
                });
            });
            t.row(|r| {
                r.cell(|c| {
                    c.paragraph().text("a");
                });
                r.cell(|_| {});
            });
        });
    })
}

fn frost_table_by_model_writes() -> Document<Chosen> {
    let doc = handle(&["before"]).0;
    doc.edit(EditOptions::undoable("Table"), |w| {
        let first = w.read().first_block().id().clone();
        let id = w.insert_table(Where::After(first), 3, 3)?;
        let starts: Vec<_> = w
            .read()
            .blocks()
            .skip(1)
            .map(|b| b.start().clone())
            .collect();
        let texts = ["Plot", "Dates", "", "North", "May 3", "Jun 1", "", "a", ""];
        for (at, text) in starts.iter().zip(texts).rev() {
            if !text.is_empty() {
                w.insert(at, text)?;
            }
        }
        let map = w.read().table(&id).unwrap();
        let cell = |row, col| map.cell_at(row, col).unwrap().cell.clone();
        let (plot, dates, last_dates) = (cell(0, 0), cell(0, 1), cell(0, 2));
        let (north, below) = (cell(1, 0), cell(2, 0));
        let first_col = map.cols()[0].clone();
        let three = w.read().find("3").unwrap();
        w.format(&three, &Mark::flag(builtin::BOLD), true)?;
        let mut table = w.table(&id);
        table.set_cell_attr(&plot, "header", true)?;
        table.set_cell_attr(&dates, "header", true)?;
        table.set_cell_attr(&last_dates, "header", true)?;
        table.merge_cells(&dates, &last_dates)?;
        table.merge_cells(&north, &below)?;
        table.set_column_width(&first_col, Some(120))?;
        Ok::<_, Error>(())
    })
    .unwrap();
    doc
}

fn table_reading(doc: &Document<Chosen>) -> String {
    doc.read(|r| {
        let blocks: Vec<String> = r
            .blocks()
            .map(|b| {
                let mut kind = b.kind().clone();
                kind.attrs
                    .retain(|key, _| !matches!(key.as_str(), "table" | "row" | "col"));
                format!("{kind:?} {:?}", b.text())
            })
            .collect();
        let tables: Vec<String> = r
            .tables()
            .iter()
            .map(|id| {
                let map = r.table(id).unwrap();
                let cells: Vec<String> = map
                    .grid_cells()
                    .iter()
                    .map(|c| format!("{:?} {}", c.rect, c.header))
                    .collect();
                let widths: Vec<Option<i64>> =
                    map.cols().iter().map(|col| map.column_width(col)).collect();
                format!("{cells:?} {widths:?} {:?}", map.problems())
            })
            .collect();
        let spans: Vec<Span> = r
            .spans()
            .into_iter()
            .map(|span| match span {
                Span::Block(mut block) => {
                    block
                        .attrs
                        .retain(|key, _| !matches!(key.as_str(), "table" | "row" | "col"));
                    Span::Block(block)
                }
                text => text,
            })
            .collect();
        format!("{blocks:#?}\n{tables:#?}\n{spans:#?}")
    })
    .unwrap()
}

#[test]
fn a_table_a_fragment_builds_is_written_as_the_models_table_writes_write_it() {
    let built = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session().0,
        Initial::new().content(frost_table_content()),
    )
    .unwrap();
    let by_writes = frost_table_by_model_writes();
    assert_eq!(table_reading(&built), table_reading(&by_writes));

    let pasted = handle(&["before"]).0;
    pasted
        .edit(EditOptions::undoable("Table"), |w| {
            let first = w.read().first_block().id().clone();
            let content = Fragment::build(|f| {
                f.table(|t| {
                    t.row(|r| {
                        r.cell(|c| {
                            c.paragraph().text("one");
                        });
                    });
                });
            });
            w.insert_blocks(Where::After(first), &content)?;
            Ok::<_, Error>(())
        })
        .unwrap();
    assert_eq!(texts(&pasted), ["before", "one"]);
    assert!(pasted.read(|r| r.tables().len() == 1).unwrap());
}

#[test]
fn a_block_the_surface_does_not_let_the_person_write_goes_in_from_code_as_schema_only() {
    let schema = Schema::builtin();
    let config = every_block(&schema).blocks([builtin::PARAGRAPH]);
    let profile = Profile::new("test-notes", schema, config).with_typing_reason(TYPING);
    let doc = Document::create(
        Chosen,
        profile,
        session().0,
        Initial::new().content(Fragment::build(|f| {
            f.paragraph().text("so this is");
        })),
    )
    .unwrap();
    let label = Fragment::build(|f| {
        f.heading(1, "Ana");
    });
    let first = doc.read(|r| r.first_block().id().clone()).unwrap();
    let refused = doc
        .edit(EditOptions::undoable("Label"), |w| {
            w.insert_blocks(Where::Before(first.clone()), &label)
        })
        .unwrap_err();
    assert!(
        matches!(refused, Error::Model(ModelError::DoesNotFit(_))),
        "{refused:?}"
    );
    doc.edit(EditOptions::undoable("Label"), |w| {
        w.insert_blocks(Where::Before(first), &SchemaOnly(&label))
    })
    .unwrap();
    assert_eq!(texts(&doc), ["Ana", "so this is"]);
    let first = doc.read(|r| r.first_block().kind().clone()).unwrap();
    assert_eq!(first.type_name, builtin::HEADING);
}

#[test]
fn a_table_fragment_is_refused_where_the_surface_takes_no_tables() {
    let schema = Schema::builtin();
    let config = every_block(&schema).tables(false);
    let profile = Profile::new("test-notes", schema, config).with_typing_reason(TYPING);
    let doc = Document::create(
        Chosen,
        profile,
        session().0,
        Initial::new().content(Fragment::build(|f| {
            f.paragraph().text("before");
        })),
    )
    .unwrap();
    let refused = doc
        .edit(EditOptions::undoable("Table"), |w| {
            let first = w.read().first_block().id().clone();
            w.insert_blocks(Where::After(first), &frost_table_content())
        })
        .unwrap_err();
    assert!(
        matches!(refused, Error::Model(ModelError::DoesNotFit(_))),
        "{refused:?}"
    );
    assert_eq!(texts(&doc), ["before"]);
}
