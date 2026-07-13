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
