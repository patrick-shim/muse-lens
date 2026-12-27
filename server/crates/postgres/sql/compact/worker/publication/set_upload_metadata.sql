UPDATE library.processing_tasks AS t SET state=$1,
    details=t.details||jsonb_build_object('detected_mime_type',($2)::text,'image_format',($3)::text,'pixel_width',($4)::integer,'pixel_height',($5)::integer,'display_width',($6)::integer,'display_height',($7)::integer) WHERE (t.id=$8) AND (t.kind='upload')
