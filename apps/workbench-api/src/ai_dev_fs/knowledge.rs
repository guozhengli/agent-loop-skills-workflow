pub struct KnowledgeProjection<'a> {
    pub candidate_id: &'a str,
    pub acceptance_id: &'a str,
    pub project_id: &'a str,
    pub demand_id: &'a str,
    pub task_id: &'a str,
    pub run_id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub created_at: &'a str,
}

pub struct KnowledgeFeedbackProjection<'a> {
    pub feedback_id: &'a str,
    pub candidate_id: &'a str,
    pub value: i64,
    pub note: Option<&'a str>,
    pub created_at: &'a str,
}

pub fn render(projection: &KnowledgeProjection<'_>) -> Vec<u8> {
    format!(
        "# Knowledge Candidate\n\n- Candidate id: `{}`\n- Acceptance id: `{}`\n- Project id: `{}`\n- Demand id: `{}`\n- Task id: `{}`\n- Run id: `{}`\n- Created at: `{}`\n\n## Title\n\n{}\n\n## Body\n\n{}\n",
        projection.candidate_id,
        projection.acceptance_id,
        projection.project_id,
        projection.demand_id,
        projection.task_id,
        projection.run_id,
        projection.created_at,
        projection.title,
        projection.body,
    )
    .into_bytes()
}

pub fn append_feedback(base: &[u8], projection: &KnowledgeFeedbackProjection<'_>) -> Vec<u8> {
    let mut output = base.to_vec();
    if !output.ends_with(b"\n") {
        output.push(b'\n');
    }
    output.extend_from_slice(b"\n## Feedback\n\n");
    output.extend_from_slice(format!("- Feedback id: `{}`\n", projection.feedback_id).as_bytes());
    output.extend_from_slice(format!("- Candidate id: `{}`\n", projection.candidate_id).as_bytes());
    output.extend_from_slice(format!("- Value: `{}`\n", projection.value).as_bytes());
    output.extend_from_slice(format!("- Created at: `{}`\n", projection.created_at).as_bytes());
    output.extend_from_slice(b"\n### Note\n\n");
    output.extend_from_slice(projection.note.unwrap_or("No note provided.").as_bytes());
    output.push(b'\n');
    output
}
